mod api;

use api::{Api, Chat, Error, Job, Message, Result, Session, printable};
use reqwest::Method;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::time::{Duration, Instant};
use std::{env, thread};

fn input(label: &str) -> Result<String> {
    print!("{label}");
    io::stdout()
        .flush()
        .map_err(|_| Error::Message("Terminal unavailable".into()))?;
    let mut s = String::new();
    if io::stdin()
        .read_line(&mut s)
        .map_err(|_| Error::Message("Cannot read input".into()))?
        == 0
    {
        return Err(Error::Message("Input closed".into()));
    }
    Ok(s.trim().to_string())
}

fn authenticate(api: &mut Api, register: bool) -> Result<()> {
    let username = input("Username: ")?;
    let passphrase = rpassword::prompt_password("Passphrase: ")
        .map_err(|_| Error::Message("A terminal is required for hidden passphrase input".into()))?;
    let mut form = json!({"username": username, "passphrase": passphrase});
    if register {
        form["personality"] = json!(input(
            "How would you like your companion to speak with you? "
        )?);
        api.call::<Value>(Method::POST, "/auth/register", Some(&form))?;
        form.as_object_mut().unwrap().remove("personality");
    }
    let session: Session = api.call(Method::POST, "/auth/login", Some(&form))?;
    api.token = Some(session.token);
    Ok(())
}

fn poll(api: &Api, mut job: Job, timeout: Duration, interval: Duration) -> Result<()> {
    let started = Instant::now();
    loop {
        match job.status.as_str() {
            "completed" => {
                let answer = job
                    .result
                    .ok_or_else(|| Error::Message("Completed job has no reply".into()))?;
                println!("Companion: {}", printable(&answer));
                return Ok(());
            }
            "unavailable" | "stalled" => {
                println!(
                    "{} Use /retry to resubmit job {}.",
                    printable(job.detail.as_deref().unwrap_or("Delivery interrupted.")),
                    job.id
                );
                return Ok(());
            }
            "queued" | "submitting" | "processing" | "uncertain" => {}
            _ => return Err(Error::Message("Unknown job status".into())),
        }
        if started.elapsed() >= timeout {
            println!(
                "Job {} is {}. Use /status to check again.",
                job.id,
                printable(&job.status)
            );
            return Ok(());
        }
        thread::sleep(interval.min(timeout.saturating_sub(started.elapsed())));
        job = api.call(Method::GET, &format!("/jobs/{}", job.id), None)?;
    }
}

fn chat(api: &Api, selected: &Chat, timeout: Duration, interval: Duration) -> Result<()> {
    let path = format!("/conversations/{}/messages", selected.id);
    let pending_path = format!("/conversations/{}/active-job", selected.id);
    let history: Vec<Message> = api.call(Method::GET, &path, None)?;
    println!("\n{}", printable(&selected.title));
    for message in history {
        println!(
            "{}: {}",
            if message.role == "assistant" {
                "Companion"
            } else {
                "You"
            },
            printable(&message.content)
        );
    }
    let pending: Option<Job> = api.call(Method::GET, &pending_path, None)?;
    let mut last_id = pending.as_ref().map(|job| job.id.clone());
    if let Some(job) = pending {
        println!(
            "Job {} is {}. Use /status or /retry.",
            job.id,
            printable(&job.status)
        );
    }
    println!("Type a message, /status, /retry, or /back.");
    loop {
        let line = input("You> ")?;
        let job = match line.as_str() {
            "" => continue,
            "/back" => return Ok(()),
            "/status" | "/retry" => {
                let active: Option<Job> = api.call(Method::GET, &pending_path, None)?;
                if let Some(job) = active {
                    if line == "/retry" {
                        api.submit(&format!("/jobs/{}/retry", job.id), None)?
                    } else {
                        job
                    }
                } else if let Some(ref id) = last_id {
                    api.call(Method::GET, &format!("/jobs/{id}"), None)?
                } else {
                    println!("No pending job. Reopen this chat to refresh history.");
                    continue;
                }
            }
            _ => api.submit(&path, Some(&json!({"content": line})))?,
        };
        println!("Job {} ({})", job.id, printable(&job.status));
        last_id = Some(job.id.clone());
        poll(api, job, timeout, interval)?;
    }
}

fn conversations(api: &mut Api, timeout: Duration, interval: Duration) -> Result<bool> {
    let chats: Vec<Chat> = api.call(Method::GET, "/conversations", None)?;
    for (i, c) in chats.iter().enumerate() {
        println!("{}. {}", i + 1, printable(&c.title));
    }
    let choice = input("Choose a number, new, logout, or exit: ")?;
    let selected = match choice.as_str() {
        "logout" => {
            api.logout()?;
            api.token = None;
            return Ok(true);
        }
        "exit" => {
            api.logout()?;
            return Ok(false);
        }
        "new" => api.call(
            Method::POST,
            "/conversations",
            Some(&json!({"title": input("Conversation title: ")?})),
        )?,
        _ => {
            let index = choice.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            if let Some(chat_ref) = index.and_then(|i| chats.get(i)) {
                chat(api, chat_ref, timeout, interval)?;
            } else {
                println!("Unknown conversation.");
            }
            return Ok(true);
        }
    };
    chat(api, &selected, timeout, interval)?;
    Ok(true)
}

fn seconds(name: &str, default: u64) -> Result<Duration> {
    match env::var(name) {
        Ok(value) => value
            .parse::<u64>()
            .ok()
            .filter(|n| (1..=3600).contains(n))
            .map(Duration::from_secs)
            .ok_or_else(|| Error::Message(format!("Invalid {name}"))),
        Err(_) => Ok(Duration::from_secs(default)),
    }
}

fn run() -> Result<()> {
    let url = env::var("COMPANION_API_URL").unwrap_or_else(|_| "http://127.0.0.1:8000".into());
    let mut api = Api::new(&url)?;
    let timeout = seconds("CLI_POLL_SECONDS", 30)?;
    let interval = seconds("CLI_POLL_INTERVAL", 1)?;
    println!("AI Companion");
    loop {
        let result = if api.token.is_none() {
            match input("login, register, or exit: ")?.as_str() {
                "exit" => break,
                "login" => authenticate(&mut api, false).map(|_| true),
                "register" => authenticate(&mut api, true).map(|_| true),
                _ => {
                    println!("Unknown choice.");
                    continue;
                }
            }
        } else {
            conversations(&mut api, timeout, interval)
        };
        match result {
            Ok(false) => break,
            Ok(true) => {}
            Err(Error::Expired) => {
                api.token = None;
                eprintln!("{}", Error::Expired);
            }
            Err(Error::Message(s)) if s == "Input closed" => break,
            Err(e) => {
                eprintln!("{e}");
                // Let the user exit or retry if even listing conversations is offline.
                if api.token.is_some() && input("Enter to return, or exit: ")? == "exit" {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
