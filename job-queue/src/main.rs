use job_queue::server::TcpServer;

pub mod job;
pub mod queue;
pub mod server;
pub mod command;
pub mod retry;
pub mod file_handling;

fn main(){
    let mut server = match TcpServer::bind("127.0.0.1:7075") {
    Ok(server) => server,
    Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
        eprintln!("Failed to load snapshot: {error}");
        eprintln!("Restore or rebuild the snapshot before starting the server.");
        std::process::exit(1);
    }
    Err(error) => {
        eprintln!("Failed to start server: {error}");
        std::process::exit(1);
    }
};
    server.start();
}
