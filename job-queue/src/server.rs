use std::{
    io::{BufReader, BufRead, Write},
    net::{TcpListener, TcpStream}
};
use crate::{command::Response, queue::QueueManager};
use crate::command::ProtocolParser;


pub struct TcpServer {
    listener: TcpListener,
    queue_manager: QueueManager
}

impl TcpServer {

    pub fn bind(addr: &str) -> std::io::Result<Self>{
        Ok(Self { 
            listener: TcpListener::bind(addr)?,
            queue_manager: QueueManager::new()
        })
    }
    pub fn start(&mut self){
        // self.listener = TcpListener::bind("127.0.0.1:7878").unwrap();
        // self.parser = ProtocolParser{};
        // self.queue_manager = QueueManager::new();

        // for loop has been replaced by loop iterator
        // Because for has been taking mutable borrowing, but I need to borrow it
        // as mutable in other places, also!
        
        let mut line_number : u64= 0;
        loop {
            // This function handles timeouts
            self.queue_manager.check_timeouts();
            let (stream, _) = self.listener.accept().unwrap();

            // let port = self.listener.local_addr().unwrap().port();
            // eprintln!("Server is listening on port: {}", port);

            self.handle_connection(stream, line_number);
            line_number += 1;
        }
    }
    pub fn handle_connection(&mut self, mut stream: TcpStream, line_num: u64) {
        let mut buffer = BufReader::new(&stream);
        let mut request = String::new();
        buffer.read_line(&mut request).unwrap();
        let response = match ProtocolParser::parse(request) {
            Ok(command) => self.queue_manager.accept_command(line_num, command),
            //eprintln() shows the error on the server side
            Err(error) => {
                eprintln!("Could not parse request: {error}");
                Response::Error(error)
            },
        };
       let response_text = response.wire_in();
       drop(buffer);

        // Sending responses
       if let Err(error) = stream.write_all(response_text.as_bytes()) {
            eprintln!("Response could not be sent : {error}");
       }
    }
    // pub fn send_response(&self){
    //     todo!();
    // }
}