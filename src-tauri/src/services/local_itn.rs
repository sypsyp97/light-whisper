use std::borrow::Cow;
use std::future::Future;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use parking_lot::Mutex;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use tokio::process::{Child, Command};

use super::{local_itn_guard, local_itn_identifiers, local_itn_model};

const RUNTIME_PATH: &str = "resources/itn";
const MODEL_FILE: &str = "qwen3-itn-r2-q8_0.gguf";
const MODEL_URL: &str = "https://huggingface.co/yipengsun/light-whisper-itn/resolve/6321f14ff95f4b0bc9f1e4c45e5f67117b72dc38/qwen3-itn-r2-q8_0.gguf";
const MODEL_BYTES: u64 = 639_446_720;
const MODEL_SHA256: &str = "3ad44828e9a9b5b8245639f62ec233a32c27cae19e5b3bc9c41170733d3d35bd";
const SERVER_FILE: &str = "llama-server.exe";
const MAX_INPUT_BYTES: usize = 1200;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(crate) struct LocalItn {
    request: tokio::sync::Mutex<()>,
    state: Mutex<ProcessState>,
    client: OnceLock<Option<reqwest::Client>>,
    model: tokio::sync::OnceCell<PathBuf>,
    download: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct ProcessState {
    closed: bool,
    server: Option<Server>,
}

#[derive(Clone)]
struct Endpoint {
    url: String,
    key: String,
    instance: String,
}

struct Server {
    child: Child,
    endpoint: Endpoint,
    system_prompt: String,
}

struct Request<'a> {
    state: &'a Mutex<ProcessState>,
    successful: bool,
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        if !self.successful {
            self.state.lock().server.take();
        }
    }
}

#[derive(Deserialize)]
struct Completion {
    content: String,
    stop_type: String,
    truncated: bool,
}

impl Server {
    fn start(root: &Path, model: &Path) -> Option<Self> {
        let runtime = root.join(RUNTIME_PATH);
        let exe = runtime.join(SERVER_FILE);
        if !exe.is_file() || !model.is_file() {
            return None;
        }
        let system_prompt = std::fs::read_to_string(runtime.join("system_prompt.txt")).ok()?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let mut random = [0_u8; 32];
        rand::rngs::OsRng.try_fill_bytes(&mut random).ok()?;
        let encoding = &base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let key = base64::Engine::encode(encoding, &random[..16]);
        let instance = base64::Engine::encode(encoding, &random[16..]);
        let settings = json!({ "itn_instance": instance }).to_string();
        let mut command = Command::new(exe);
        command
            .current_dir(runtime)
            .arg("--model")
            .arg(model)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--api-key",
                &key,
                "--webui-config",
                &settings,
                "--offline",
                "--no-webui",
                "--log-disable",
                "--parallel",
                "1",
                "--ctx-size",
                "2048",
                "--threads",
                "6",
                "--threads-batch",
                "6",
                "--gpu-layers",
                "0",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (name, _) in
            std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("LLAMA_ARG_"))
        {
            command.env_remove(name);
        }
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

        drop(listener);
        let child = command.spawn().ok()?;
        Some(Self {
            child,
            endpoint: Endpoint {
                url: format!("http://127.0.0.1:{port}"),
                key,
                instance,
            },
            system_prompt,
        })
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl LocalItn {
    fn model_path() -> PathBuf {
        crate::utils::paths::get_data_dir()
            .join("models/itn")
            .join(MODEL_FILE)
    }

    async fn cached_model(&self) -> Option<&Path> {
        self.model
            .get_or_try_init(|| async {
                let path = Self::model_path();
                local_itn_model::verify_model(&path, MODEL_BYTES, MODEL_SHA256).await?;
                Ok::<_, std::io::Error>(path)
            })
            .await
            .ok()
            .map(PathBuf::as_path)
            .filter(|path| path.is_file())
    }

    pub(crate) async fn model_status(
        &self,
        resource_root: &Path,
        download: bool,
    ) -> Result<Option<bool>, String> {
        let runtime = resource_root.join(RUNTIME_PATH);
        if !runtime.join(SERVER_FILE).is_file() || !runtime.join("system_prompt.txt").is_file() {
            return Ok(None);
        }
        if !download {
            return Ok(Some(self.cached_model().await.is_some()));
        }
        let _serial = self
            .download
            .try_lock()
            .map_err(|_| "ITN model download in progress")?;
        if self.cached_model().await.is_some() {
            return Ok(Some(true));
        }
        let result = async {
            let client = reqwest::Client::builder()
                .https_only(true)
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(Duration::from_secs(60))
                .timeout(Duration::from_secs(2 * 60 * 60))
                .build()
                .map_err(std::io::Error::other)?;
            let path = Self::model_path();
            local_itn_model::download_verified(
                &client,
                MODEL_URL,
                &path,
                MODEL_BYTES,
                MODEL_SHA256,
            )
            .await?;
            let _ = self.model.set(path);
            Ok::<_, std::io::Error>(())
        }
        .await;
        result.map(|()| Some(true)).map_err(|error| {
            log::warn!("ITN model download failed: {error}");
            "ITN model download failed".to_owned()
        })
    }

    fn client(&self) -> Option<&reqwest::Client> {
        self.client
            .get_or_init(|| {
                reqwest::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(Duration::from_millis(300))
                    .build()
                    .ok()
            })
            .as_ref()
    }

    async fn completion(&self, root: &Path, source: &str) -> Option<String> {
        let model = self.cached_model().await?;
        let client = self.client()?;
        let _serial = self.request.lock().await;
        let mut request = Request {
            state: &self.state,
            successful: false,
        };
        let (endpoint, prompt) = {
            let mut process = self.state.lock();
            if process.closed {
                return None;
            }
            if process
                .server
                .as_mut()
                .is_none_or(|server| !server.is_running())
            {
                process.server = Server::start(root, model);
            }
            let server = process.server.as_ref()?;
            let system = server.system_prompt.trim();
            let prompt = format!(
                "<|im_start|>system\n{system}<|im_end|>\n<|im_start|>user\n{source}<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
            );
            (server.endpoint.clone(), prompt)
        };
        // Check the instance nonce, which is independent of the request key
        // and only returned by the authenticated properties endpoint.
        let props = format!("{}/props", endpoint.url);
        loop {
            if !self
                .state
                .lock()
                .server
                .as_mut()
                .is_some_and(Server::is_running)
            {
                return None;
            }
            match client.get(&props).bearer_auth(&endpoint.key).send().await {
                Ok(response) if response.status().is_success() => {
                    let response = response.json().await.ok()?;
                    if !identifies_server(&response, &endpoint.instance) {
                        return None;
                    }
                    break;
                }
                Ok(response) if response.status() != reqwest::StatusCode::SERVICE_UNAVAILABLE => {
                    return None;
                }
                _ => tokio::time::sleep(Duration::from_millis(30)).await,
            }
        }
        let completion: Completion = client
            .post(format!("{}/completion", endpoint.url))
            .bearer_auth(&endpoint.key)
            .json(&json!({
                "prompt": prompt,
                "n_predict": (source.chars().count() * 2 + 16).clamp(32, 512),
                "temperature": 0.0,
                "stream": false,
                "cache_prompt": true,
                "stop": ["<|im_end|>", "<|im_start|>"],
            }))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        request.successful = true;
        if completion.truncated || !matches!(completion.stop_type.as_str(), "eos" | "word") {
            return None;
        }
        Some(completion.content)
    }

    pub(crate) fn shutdown(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        state.server.take();
    }
}

pub(super) fn identifies_server(response: &serde_json::Value, expected: &str) -> bool {
    response
        .pointer("/webui_settings/itn_instance")
        .and_then(serde_json::Value::as_str)
        == Some(expected)
}

fn eligible(source: &str, normalized_identifier: bool) -> bool {
    source.len() <= MAX_INPUT_BYTES
        && !source.contains("<|")
        && !source.contains(['\r', '\n', '\0'])
        && (normalized_identifier
            || source.contains(|c: char| "零〇一二两三四五六七八九十百千万亿".contains(c))
            || [
                "点",
                "升",
                "平方",
                "立方",
                "乘以",
                "除以",
                "叉",
                "QQ号",
                "举马过河",
            ]
            .iter()
            .any(|cue| source.contains(cue)))
}

pub(super) async fn prepare_with<'a, F: Future<Output = Option<String>>>(
    source: &'a str,
    enabled: bool,
    timeout: Duration,
    inference: F,
) -> Cow<'a, str> {
    if !enabled {
        return Cow::Borrowed(source);
    }
    let normalized = local_itn_identifiers::normalize(source);
    if eligible(source, matches!(normalized, Cow::Owned(_))) {
        if let Ok(Some(candidate)) = tokio::time::timeout(timeout, inference).await {
            if local_itn_guard::accepts(source, &candidate) {
                return Cow::Owned(local_itn_identifiers::normalize(&candidate).into_owned());
            }
        }
    }
    Cow::Owned(local_itn_identifiers::fallback(&normalized))
}

pub(crate) async fn prepare<'a>(
    local: &LocalItn,
    resource_root: Option<&Path>,
    source: &'a str,
    enabled: bool,
) -> Cow<'a, str> {
    prepare_with(source, enabled, REQUEST_TIMEOUT, async {
        local.completion(resource_root?, source).await
    })
    .await
}

#[cfg(test)]
mod release_pin {
    use super::*;

    #[test]
    fn release_pins_verified_q8_artifact() {
        assert_eq!(MODEL_FILE, "qwen3-itn-r2-q8_0.gguf");
        let path = MODEL_URL
            .strip_prefix("https://huggingface.co/yipengsun/light-whisper-itn/resolve/")
            .unwrap();
        let (revision, file) = path.split_once('/').unwrap();
        assert_eq!(file, MODEL_FILE);
        assert_eq!(revision.len(), 40);
        assert!(revision.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(MODEL_BYTES, 639_446_720);
        assert_eq!(
            MODEL_SHA256,
            "3ad44828e9a9b5b8245639f62ec233a32c27cae19e5b3bc9c41170733d3d35bd"
        );
    }
}
