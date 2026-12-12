
use crate::job::Job;
#[derive(Debug)]
pub enum Command {
    ADD {payload: String},
    TAKE,
    CONFIRM {job_id: u64}
}

#[derive(Debug)]
pub enum Response {
    Add {id: u64},
    Taken(Option<Job>),
    Confirmed{job_id: u64, success: bool},
    Error(String)
}

impl Response {
    pub fn wire_in(&self) -> String {
        match self {
            Response::Add { id } => format!("OK ADD {id}\n"),
            Response::Taken ( Some(job))  => format!("OK TAKEN {} {}\n", job.id, job.payload),
            Response::Confirmed { job_id, success } => {
                if *success {
                    format!("OK CONFIRMED : {job_id}, STATUS : {success}\n")
                } else {
                    format!("NOT CONFIRMED : {job_id}, STATUS : {success}\n")
                }
                },
            Response::Taken(None) => "OK EMPTY\n".to_string(),
            Response::Error(message) => format!("ERR {message}\n")
        }
    }
}


pub struct ProtocolParser { }

impl ProtocolParser {
    pub fn parse(request: String) -> Result<Command, String> {
        let request = request.trim();
        // SPLITTING INTO TWO PARTS BASED BY WHITE SPACE, FIRST COMMAND AND REST!
        let (first, rest) = request
        .split_once(char::is_whitespace)
        .unwrap_or((request, "")); // If we receive "take", (request, "") statement only returns "take" and ""

        // COMMAND MATCH
        match first.to_ascii_lowercase().as_str() { // .as_str() function converts &str into String
            "add" => Ok(Command::ADD { payload: rest.to_string() }),
            "take" => Ok(Command::TAKE),
            "confirm" => {
                let id = rest.trim().parse::<u64>()     
                // ::<data_type> -> called turbofish, returns Result<data_type, ParseIntError>
                .map_err(|_| "confirm requires a numeric job ID".to_string())?; 
            // .map_err() converts a parse failure into Err("message"), or Ok(result)
            Ok(Command::CONFIRM { job_id: id })
            },
            "" => Err("empty command".to_string()),
            _ => Err(format!("unknown command: {first}"))
        }
    }
}