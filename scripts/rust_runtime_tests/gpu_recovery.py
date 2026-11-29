"""Exercise automatic CUDA recovery through engine.exe with a controlled native DLL."""
import argparse
import base64
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from engine_protocol import Wire, match, require


def run(engine, assets, cache, case):
    with tempfile.TemporaryDirectory(prefix="lw-recovery-") as tmp:
        stage = Path(tmp)
        internal = stage / "_internal"
        internal.mkdir()
        shutil.copy2(engine, stage / "engine.exe")
        for name in ("onnxruntime.dll", "kaldi-native-fbank-core.dll"):
            shutil.copy2(assets.parent / name, stage / name)
        for name in ("fireredvad_cmvn.json", "fireredvad_vad.onnx"):
            shutil.copy2(assets / name, internal / name)
        fixture = Path(__file__).resolve().parents[2] / "rust-runtime/crates/native-asr/tests/fixtures/audiocpp.rs"
        dll = stage / "audiocpp.dll"
        subprocess.run(["rustc", str(fixture), "--edition=2021", "--crate-type=cdylib", "-o", str(dll)], check=True)
        for backend in ("cpu", "cuda"):
            destination = internal / "r2t2-native" / backend
            destination.mkdir(parents=True)
            shutil.copy2(dll, destination / dll.name)
        pressure = stage / "pressure"
        pressure.touch()
        trace = stage / "native.log"
        family = "confucius4-r2t2"
        if case == "qwen_stats":
            family = "qwen3-asr-0.6b"
            cache = stage / "cache"
            # The test DLL ignores weights; exercise the engine's offline Qwen cache lookup.
            weights = (cache / "models--audio-cpp--audio.cpp-gguf/snapshots/fixture"
                       / "Qwen3-ASR-0.6B-GGUF/qwen3-asr-0.6b-q8_0.gguf")
            weights.parent.mkdir(parents=True)
            with weights.open("wb") as model:
                model.truncate(1_000_000)
        env = dict(os.environ, PATH=str(assets.parent) + os.pathsep + os.environ["PATH"],
                   HF_HUB_CACHE=str(cache), HF_HUB_OFFLINE="1", LIGHT_WHISPER_DATA_DIR=str(stage / "data"),
                   LIGHT_WHISPER_AUDIO_PROCESSING="0", LIGHT_WHISPER_NATIVE_THREADS="1",
                   LIGHT_WHISPER_GPU_IDLE_SECONDS="0",
                   LW_FIXTURE_CASE="gpu_unsupported" if case == "unsupported" else "gpu_pressure",
                   LW_FIXTURE_TRACE=str(trace), LW_FIXTURE_ABI="1536", LW_FIXTURE_PRESSURE=str(pressure))

        def attempts(backend):
            return sum(line.startswith("session ") and f" {backend} " in line
                       for line in trace.read_text().splitlines())

        child = subprocess.Popen([str(stage / "engine.exe"), "serve", "--engine", family],
                                 cwd=stage, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 text=True, encoding="utf-8")
        try:
            wire = Wire(child, {"responses": []})
            match(wire.receive("startup"), success=True, model_loaded=True, backend="cpu")
            require(attempts("cuda") == attempts("cpu") == 1, "expected one startup attempt per backend")
            if case == "suspended":
                wire.request("set_gpu_idle", seconds=10)
                match(wire.request("status"), initialized=True, model_loaded=True, backend="cpu")
                wire.request("set_gpu_idle", seconds=1)
            if case == "recovery":
                ready_at = time.monotonic()
                deadline = ready_at + 45
                while attempts("cuda") < 2 and time.monotonic() < deadline:
                    time.sleep(0.1)
                require(attempts("cuda") == 2, "idle CPU fallback never retried the failed CUDA allocation")
                require(time.monotonic() - ready_at >= 25, "CUDA retried before its cooldown")
                match(wire.request("status"), model_loaded=True, backend="cpu")
                match(wire.request("stream_start", session_id=7), backend="cpu")
                pressure.unlink()
                time.sleep(32)
                require(attempts("cuda") == 2, "CUDA probed during an active CPU stream")
                match(wire.request("stream_finish", session_id=7), backend="cpu")
                match(wire.request("stats")["stats"], transcription_count=1)
                deadline = time.monotonic() + 45
                while time.monotonic() < deadline:
                    status = wire.request("status")
                    if status.get("backend") == "cuda":
                        break
                    time.sleep(0.25)
                match(status, backend="cuda", device="cuda", model_loaded=True)
                match(wire.request("stats")["stats"], transcription_count=1)
                match(wire.request("stream_start", False, session_id=7), type="stream_error")
                match(wire.request("stream_start", session_id=8), backend="cuda")
                wire.request("stream_cancel", session_id=8)
                require(attempts("cpu") == 1, "retry re-created the working CPU recognizer")
            elif case == "qwen_stats":
                # Real CPU VAD rejects synthetic silence. Capture its nonzero counters and timing.
                silence = base64.b64encode(bytes(32_000)).decode("ascii")
                wire.request("transcribe", audio_base64=silence, audio_format="pcm_s16le", sample_rate=16_000)
                before = wire.request("stats")["stats"]
                match(before, vad_calls=1, vad_rejected=1)
                require(before["average_vad_ms"] > 0, "VAD timing missing before promotion")
                pressure.unlink()
                deadline = time.monotonic() + 45
                while attempts("cuda") < 2 and time.monotonic() < deadline:
                    time.sleep(0.1)
                after = wire.request("stats")["stats"]
                match(after, backend="cuda", vad_calls=before["vad_calls"], vad_rejected=before["vad_rejected"],
                      average_vad_ms=before["average_vad_ms"])
            elif case == "retry_unsupported":
                # Change only the synthetic native failure after successful CPU startup.
                pressure.write_text("unsupported")
                deadline = time.monotonic() + 45
                while attempts("cuda") < 2 and time.monotonic() < deadline:
                    time.sleep(0.1)
                require(attempts("cuda") == 2, "missing retry after initial memory pressure")
                match(wire.request("status"), model_loaded=True, backend="cpu", device="cpu")
                time.sleep(35)
                require(attempts("cuda") == 2, "permanent retry failure left the CUDA timer armed")
                match(wire.request("stream_start", session_id=1), backend="cpu")
                wire.request("stream_cancel", session_id=1)
            else:
                time.sleep(35)
                require(attempts("cuda") == 1, f"unexpected CUDA attempt in {case}")
                status = wire.request("status")
                if case == "suspended":
                    match(status, initialized=False, gpu_suspended=True)
                else:
                    match(status, initialized=True, backend="cpu")
            wire.request("exit")
            require(child.wait(timeout=10) == 0, "unclean engine shutdown")
        finally:
            if child.poll() is None:
                child.kill()
            child.wait(timeout=10)
            child.stdin.close()
            child.stdout.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--assets", type=Path, required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--case", choices=("recovery", "suspended", "unsupported", "retry_unsupported", "qwen_stats"), default="recovery")
    args = parser.parse_args()
    run(args.engine.resolve(), args.assets.resolve(), args.cache.resolve(), args.case)
