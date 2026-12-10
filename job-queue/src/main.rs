use job_queue::server::TcpServer;

pub mod job;
pub mod queue;
pub mod server;
pub mod command;
pub mod retry;
pub mod file_handling;

fn main(){
    let mut server = TcpServer::bind("127.0.0.1:7878").unwrap();
    server.start();
}
