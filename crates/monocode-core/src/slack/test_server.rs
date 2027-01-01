//! A stand-in for Slack's Web API in tests: one answer per method, over HTTP on a local port.
use super::BOT_TOKEN_ENTRY;
use crate::git_credentials::Secret;
use crate::mono::vault::{NewEntry, Vault};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Answers each request with the next answer given for its method (the last one repeats) and keeps
/// the methods asked. An unknown method answers `unknown_method`.
pub(super) fn serve(answers: Vec<(&'static str, Value)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let (base, asked, _) = serve_with_bodies(answers);
    (base, asked)
}

type Log = Arc<Mutex<Vec<String>>>;

/// [`serve`], and what each request carried (its head and body).
pub(super) fn serve_with_bodies(mut answers: Vec<(&'static str, Value)>) -> (String, Log, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (asked, bodies) = (Log::default(), Log::default());
    let (log, raw) = (asked.clone(), bodies.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let want = head
                        .lines()
                        .filter_map(|l| l.split_once(':'))
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= want {
                        break;
                    }
                }
                match stream.read(&mut chunk) {
                    Ok(n) if n > 0 => request.extend_from_slice(&chunk[..n]),
                    _ => break,
                }
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_owned();
            let method = path
                .trim_start_matches('/')
                .split('?')
                .next()
                .unwrap_or("")
                .to_owned();
            let at = answers.iter().position(|(m, _)| *m == method);
            let answer = match at {
                Some(at) => {
                    let value = answers[at].1.clone();
                    if answers.iter().filter(|(m, _)| *m == method).count() > 1 {
                        answers.remove(at);
                    }
                    value
                }
                None => serde_json::json!({"ok": false, "error": "unknown_method"}),
            };
            log.lock().unwrap().push(method);
            raw.lock().unwrap().push(text);
            // `_scopes` is the header Slack names a token's scopes in.
            let scopes = answer["_scopes"]
                .as_str()
                .unwrap_or("chat:write,users:read")
                .to_owned();
            let body = answer.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-OAuth-Scopes: {scopes}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, asked, bodies)
}

pub(super) fn add_bot_token(vault: &Vault) {
    vault
        .add(NewEntry {
            name: BOT_TOKEN_ENTRY.into(),
            origin: String::new(),
            username: String::new(),
            note: String::new(),
            value: Secret::new(concat!("xo", "xb-", "FAKE").into()),
        })
        .unwrap();
}
