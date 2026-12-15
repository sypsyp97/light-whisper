---- MODULE Q8Pin ----
CONSTANT SkipDigest
VARIABLES candidate, ready
Pin == [file |-> "qwen3-itn-r2-q8_0.gguf", bytes |-> 639446720,
        digest |-> "3ad44828e9a9b5b8245639f62ec233a32c27cae19e5b3bc9c41170733d3d35bd"]
Init == /\ candidate \in [file : {Pin.file, "legacy"}, bytes : {Pin.bytes, 0},
                          digest : {Pin.digest, "other"}]
        /\ ready = FALSE
Next == /\ UNCHANGED candidate
        /\ ready' = (candidate.file = Pin.file /\ candidate.bytes = Pin.bytes
                     /\ (SkipDigest \/ candidate.digest = Pin.digest))
ExactPin == ready => candidate = Pin
====
