use reqwest::blocking::Client;
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

#[derive(Debug)]
pub enum Error {
    Expired,
    Message(String),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired => write!(f, "Session expired. Please log in again."),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize)]
pub struct Session {
    pub token: String,
}
#[derive(Deserialize)]
pub struct Chat {
    pub id: String,
    pub title: String,
}
#[derive(Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}
#[derive(Deserialize)]
pub struct Job {
    pub id: String,
    pub status: String,
    pub result: Option<String>,
    pub detail: Option<String>,
}

pub struct Api {
    base: Url,
    client: Client,
    pub token: Option<String>,
}

impl Api {
    pub fn new(raw: &str) -> Result<Self> {
        let base = Url::parse(raw).map_err(|_| Error::Message("Invalid API URL".into()))?;
        let host = base.host_str().unwrap_or("").trim_matches(['[', ']']);
        let local = host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !(base.scheme() == "https" || (local && base.scheme() == "http"))
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path() != "/"
            || host.is_empty()
        {
            return Err(Error::Message(
                "Use an HTTPS API origin, or HTTP on loopback.".into(),
            ));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::Message("Could not initialize HTTP".into()))?;
        Ok(Self {
            base,
            client,
            token: None,
        })
    }

    fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(StatusCode, Vec<u8>)> {
        let url = self
            .base
            .join(path)
            .map_err(|_| Error::Message("Invalid request path".into()))?;
        let mut req = self.client.request(method, url);
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        if let Some(body) = body {
            req = req.json(body);
        }
        let resp = req.send().map_err(|_| {
            Error::Message("Cannot reach API. Reopen the chat to check pending work.".into())
        })?;
        let code = resp.status();
        if code == StatusCode::UNAUTHORIZED {
            return Err(if self.token.is_some() {
                Error::Expired
            } else {
                Error::Message("Invalid credentials".into())
            });
        }
        let data = resp
            .bytes()
            .map_err(|_| Error::Message("Incomplete API reply".into()))?;
        Ok((code, data.to_vec()))
    }

    pub fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<T> {
        let (code, data) = self.request(method, path, body)?;
        if !code.is_success() {
            return Err(http_error(code, &data));
        }
        decode(&data)
    }

    pub fn submit(&self, path: &str, body: Option<&Value>) -> Result<Job> {
        let (code, data) = self.request(Method::POST, path, body)?;
        if code == StatusCode::SERVICE_UNAVAILABLE {
            // An ambiguous ADD still has a durable application job ID for polling.
            if let Ok(job) = serde_json::from_slice::<Job>(&data) {
                return Ok(job);
            }
        }
        if !code.is_success() {
            return Err(http_error(code, &data));
        }
        decode(&data)
    }

    pub fn logout(&self) -> Result<()> {
        let (code, data) = self.request(Method::POST, "/auth/logout", None)?;
        if code.is_success() {
            Ok(())
        } else {
            Err(http_error(code, &data))
        }
    }
}

fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    serde_json::from_slice(data).map_err(|_| Error::Message("Invalid API reply".into()))
}

fn http_error(code: StatusCode, data: &[u8]) -> Error {
    #[derive(Deserialize)]
    struct Detail {
        detail: String,
    }
    let detail = serde_json::from_slice::<Detail>(data)
        .ok()
        .map(|v| printable(&v.detail))
        .unwrap_or_else(|| "Request failed".into());
    Error::Message(format!("HTTP {code}: {detail}"))
}

pub fn printable(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}
