//! Browser sign-in (OAuth 2.0 authorization code with PKCE, answered on a loopback port).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::Auth;
use crate::{Error, Result, net, random_bytes};

pub const MICROSOFT_MAIL: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";
pub const MICROSOFT_CALENDAR: &str = "https://graph.microsoft.com/Calendars.ReadWrite offline_access";
pub const GOOGLE_CALENDAR: &str = "https://www.googleapis.com/auth/calendar";

/// The application registration to sign in as: built in, or entered in Settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Client {
    pub id: String,
    /// Google issues one for desktop apps. It is not treated as a secret by design.
    pub secret: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub client: Client,
    pub refresh: String,
}

fn endpoints(auth: Auth) -> Result<(&'static str, &'static str)> {
    match auth {
        Auth::Microsoft => Ok((
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        )),
        Auth::Google => Ok(("https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token")),
        Auth::Password => Err(Error::new("This account does not use browser sign-in")),
    }
}

#[derive(Deserialize)]
struct Reply {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    error_description: Option<String>,
    error: Option<String>,
}

fn token_request(url: &str, form: &[(&str, &str)]) -> Result<Reply> {
    let failed = |e: ureq::Error| Error::new(format!("Couldn't reach the sign-in service: {e}"));
    let mut response = net::http(url).post(url).send_form(form.iter().copied()).map_err(failed)?;
    let text = response.body_mut().with_config().limit(64 << 10).read_to_string().map_err(failed)?;
    let reply: Reply = serde_json::from_str(&text).map_err(|_| Error::new("The sign-in service sent an unreadable answer"))?;
    if reply.access_token.is_none() {
        let why = reply.error_description.or(reply.error).unwrap_or_default();
        return Err(Error::new(format!("Sign-in was refused: {}", why.lines().next().unwrap_or_default())));
    }
    Ok(reply)
}

/// A new access token for `scope`: (token, unix time it expires, replacement refresh token).
pub fn refresh(auth: Auth, tokens: &Tokens, scope: &str) -> Result<(String, i64, Option<String>)> {
    let mut form =
        vec![("client_id", tokens.client.id.as_str()), ("grant_type", "refresh_token"), ("refresh_token", tokens.refresh.as_str())];
    if !tokens.client.secret.is_empty() {
        form.push(("client_secret", tokens.client.secret.as_str()));
    }
    if auth == Auth::Microsoft {
        form.push(("scope", scope));
    }
    let reply = token_request(endpoints(auth)?.1, &form)?;
    Ok((reply.access_token.unwrap_or_default(), crate::now() + reply.expires_in.unwrap_or(3600), reply.refresh_token))
}

fn parameters(request_line: &str) -> std::collections::HashMap<String, String> {
    let target = request_line.split_whitespace().nth(1).unwrap_or_default();
    url::Url::parse(&format!("http://localhost{target}")).map(|u| u.query_pairs().into_owned().collect()).unwrap_or_default()
}

fn answer(stream: &mut TcpStream, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Simple Mail</title><body style=\"font:16px system-ui;padding:3em\">{text}</body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Opens the provider's sign-in page with `open` and waits for the browser to come back.
pub fn sign_in(auth: Auth, client: Client, email: &str, scopes: &[&str], open: impl Fn(&str) -> Result<()>) -> Result<Tokens> {
    if client.id.is_empty() {
        return Err(Error::new("Add the sign-in client ID in Settings first"));
    }
    let (authorize, token) = endpoints(auth)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let redirect = format!("http://localhost:{}", listener.local_addr()?.port());
    let verifier = URL_SAFE_NO_PAD.encode(random_bytes::<48>()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = URL_SAFE_NO_PAD.encode(random_bytes::<16>()?);
    let scope = scopes.join(" ");
    let mut page = url::Url::parse(authorize).map_err(|_| Error::new("Bad sign-in address"))?;
    page.query_pairs_mut()
        .append_pair("client_id", &client.id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect)
        .append_pair("scope", &scope)
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("login_hint", email)
        .append_pair("prompt", if auth == Auth::Google { "consent" } else { "select_account" });
    if auth == Auth::Google {
        page.query_pairs_mut().append_pair("access_type", "offline");
    }
    open(page.as_str())?;

    let deadline = Instant::now() + Duration::from_secs(300);
    let code = loop {
        if Instant::now() > deadline {
            return Err(Error::new("Sign-in was not finished in the browser"));
        }
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut buffer = [0u8; 8192];
        let n = stream.read(&mut buffer).unwrap_or(0);
        let params = parameters(String::from_utf8_lossy(&buffer[..n]).lines().next().unwrap_or_default());
        // Anything on this computer can knock; only the answer to our own question counts.
        if params.get("state") != Some(&state) {
            answer(&mut stream, "Nothing to do here.");
            continue;
        }
        match params.get("code") {
            Some(code) => {
                answer(&mut stream, "Signed in. You can close this tab and go back to Simple Mail.");
                break code.clone();
            }
            None => {
                answer(&mut stream, "Sign-in was cancelled.");
                return Err(Error::new("Sign-in was cancelled"));
            }
        }
    };
    let mut form = vec![
        ("client_id", client.id.as_str()),
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    if !client.secret.is_empty() {
        form.push(("client_secret", client.secret.as_str()));
    }
    // Microsoft gives a token for one service at a time; the first scope group is the one redeemed.
    if auth == Auth::Microsoft {
        form.push(("scope", scopes.first().copied().unwrap_or_default()));
    }
    let reply = token_request(token, &form)?;
    let refresh = reply.refresh_token.ok_or_else(|| Error::new("The provider did not allow staying signed in"))?;
    Ok(Tokens { client, refresh })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_answer_is_read() {
        let p = parameters("GET /?code=a%2Bb&state=xyz HTTP/1.1");
        assert_eq!((p["code"].as_str(), p["state"].as_str()), ("a+b", "xyz"));
    }
}
