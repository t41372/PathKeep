//! Loopback provider recording the exact OpenAI-compatible HTTP requests. Successful responses
//! exercise the real transport for both embedding and a two-turn tool-using assistant.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
type Hook = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;
pub struct Provider {
    pub on_embed: Hook,
    pub url: String,
    pub requests: Arc<Mutex<Vec<(String, Value)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Provider {
    pub fn new() -> Self {
        Self::with_replies(&[])
    }

    /// Override individual routes while leaving successful embeddings on the normal fixture.
    pub fn with_replies(replies: &'static [(&str, u16, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let on_embed: Hook = Default::default();
        let hook = on_embed.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                if let Ok((socket, _)) = listener.accept() {
                    serve(socket, &log, &hook, replies);
                } else {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });
        Self { on_embed, url, requests, stop, thread: Some(thread) }
    }
}
impl Drop for Provider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.take().unwrap().join().unwrap();
    }
}
/// A text with "SPREAD" in it gets a vector of its own, so a passage that points at another
/// text's vector scores differently.
fn vector(text: &str) -> [f64; 3] {
    if text.contains("kitten") {
        [1., 0., 0.]
    } else if text.contains("opposite") {
        [-1., 0., 0.]
    } else if text.contains("SPREAD") {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for b in text.bytes() {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let part = |shift: u32| ((hash >> shift) & 0xffff) as f64 / 32768. - 1.;
        [part(0), part(16), part(32) + 2.]
    } else {
        [0., 1., 0.]
    }
}
fn serve(
    mut socket: TcpStream,
    log: &Mutex<Vec<(String, Value)>>,
    hook: &Hook,
    replies: &[(&str, u16, &str)],
) {
    // The listener polls for shutdown. Read an accepted HTTP request in blocking mode.
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut input = BufReader::new(&socket);
    let mut request = String::new();
    input.read_line(&mut request).unwrap();
    let path = request.split_whitespace().nth(1).unwrap().to_string();
    let mut len = 0;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).unwrap() == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().unwrap();
        }
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes).unwrap();
    let q: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    log.lock().unwrap().push((path.clone(), q.clone()));
    if let Some((_, status, body)) = replies.iter().find(|(route, _, _)| *route == path) {
        let _ = write!(
            socket,
            "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        return;
    }
    let (mime, body) = if path.ends_with("/embeddings") {
        if let Some(call) = hook.lock().unwrap().take() {
            call();
        }
        let inputs = q["input"].as_array().unwrap();
        let data = inputs
            .iter()
            .enumerate()
            .map(|(i, v)| json!({"object":"embedding","index":i,"embedding":vector(v.as_str().unwrap())}))
            .collect::<Vec<_>>();
        ("application/json",json!({"object":"list","model":"fixture","data":data,"usage":{"prompt_tokens":1,"total_tokens":1}}).to_string())
    } else if path.ends_with("/chat/completions") {
        let tools = q["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|t| t["function"]["name"] == "search_agent_conversations");
        let called = q["messages"].as_array().into_iter().flatten().any(|m| m["role"] == "tool");
        let (delta, finish) = if tools && !called {
            (
                json!({"role":"assistant","tool_calls":[{"index":0,"type":"function","id":"lookup","function":{"name":"search_agent_conversations","arguments":"{\"query\":\"kitten\",\"limit\":1}"}}]}),
                "tool_calls",
            )
        } else {
            (json!({"role":"assistant","content":"Finished."}), "stop")
        };
        let chunk = |delta: Value, reason: Value| json!({"id":"chatcmpl-fixture","object":"chat.completion.chunk","created":1,"model":"fixture","choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
        (
            "text/event-stream",
            format!(
                "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                chunk(delta, Value::Null),
                chunk(json!({}), json!(finish))
            ),
        )
    } else {
        ("application/json", json!({"data":[{"id":"fixture","object":"model"}]}).to_string())
    };
    let _ = write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
