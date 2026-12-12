use super::*;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;

fn server(status: &str, body: &str) -> Api {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        stream.write_all(response.as_bytes()).unwrap();
    });
    Api::new(&url).unwrap()
}

#[test]
fn remote_http_and_urls_with_credentials_are_rejected() {
    assert!(Api::new("http://example.org").is_err());
    assert!(Api::new("https://user:pass@example.org").is_err());
    assert!(Api::new("https://example.org").is_ok());
}

#[test]
fn login_failure_and_expired_session_are_distinct() {
    let api = server("401 Unauthorized", "");
    assert!(matches!(
        api.call::<Value>(Method::GET, "/users/me", None),
        Err(Error::Message(_))
    ));
    let mut api = server("401 Unauthorized", "");
    api.token = Some("expired".into());
    assert!(matches!(
        api.call::<Value>(Method::GET, "/users/me", None),
        Err(Error::Expired)
    ));
}

#[test]
fn ambiguous_submission_keeps_its_application_id() {
    let api = server(
        "503 Service Unavailable",
        r#"{"id":"job-1","status":"uncertain","result":null,"detail":null}"#,
    );
    let job = api.submit("/messages", None).unwrap();
    assert_eq!(job.id, "job-1");
    // A poll deadline returns control to the chat without sending another message.
    assert!(poll(&api, job, Duration::ZERO, Duration::from_secs(1)).is_ok());
}

#[test]
fn handles_invalid_json_and_terminal_controls() {
    let api = server("200 OK", "incomplete");
    assert!(
        api.call::<Vec<Chat>>(Method::GET, "/conversations", None)
            .is_err()
    );
    assert_eq!(printable("hello\x1b\nworld"), "hello\nworld");
}
