use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
};

use job_queue::server::TcpServer;

fn connected_streams() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let client = TcpStream::connect(listener.local_addr().unwrap()).expect("connect test client");
    let (server, _) = listener.accept().expect("accept test client");
    (server, client)
}

fn send_request(server: &mut TcpServer, request: &str) -> String {
    let (server_stream, mut client_stream) = connected_streams();
    client_stream
        .write_all(request.as_bytes())
        .expect("write request to server");

    server.handle_connection(server_stream);

    let mut response = String::new();
    BufReader::new(client_stream)
        .read_line(&mut response)
        .expect("read response from server");
    response
}

#[test]
fn server_sends_a_parse_error_to_the_client() {
    let mut server = TcpServer::bind("127.0.0.1:0").expect("create test server");

    let response = send_request(&mut server, "unknown\n");

    assert_eq!(response, "ERR unknown command: unknown\n");
}

#[test]
fn server_sends_empty_queue_response() {
    let mut server = TcpServer::bind("127.0.0.1:0").expect("create test server");

    let response = send_request(&mut server, "take\n");

    assert_eq!(response, "OK EMPTY\n");
}

#[test]
fn server_handles_add_take_and_confirm_requests() {
    let mut server = TcpServer::bind("127.0.0.1:0").expect("create test server");

    assert_eq!(send_request(&mut server, "add hello\n"), "OK ADD 100\n");
    assert_eq!(
        send_request(&mut server, "take\n"),
        "OK TAKEN 100 hello\n"
    );
    assert_eq!(
        send_request(&mut server, "confirm 100\n"),
        "OK CONFIRMED : 100, STATUS : true\n"
    );
}
