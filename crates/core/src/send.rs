//! Writing a message out: its MIME form and handing it to the SMTP server.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, AsyncTokioStream, Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mail_builder::MessageBuilder;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::model::{Account, Auth, Security};
use crate::sync::{self, Secret};
use crate::{Error, Result, content, net};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Attach {
    pub name: String,
    pub mime: String,
    /// Base64.
    pub data: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub id: Option<i64>,
    pub account_id: i64,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub html: String,
    pub text: String,
    pub attachments: Vec<Attach>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// The local message being answered, to mark it so.
    pub reply_to_id: Option<i64>,
    /// Remind me if nobody has replied after this many days.
    pub remind_days: Option<u32>,
    /// An answer to an invitation, sent as a calendar part.
    pub calendar: Option<String>,
}

/// `Ada <ada@x>, bo@y` as (name, address) pairs, refusing anything that is not an address.
pub fn addresses(list: &str) -> Result<Vec<(String, String)>> {
    let mut parts = Vec::new();
    let (mut part, mut quoted) = (String::new(), false);
    for c in list.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' | ';' if !quoted => parts.push(std::mem::take(&mut part)),
            '\r' | '\n' => return Err(Error::new("An address can't contain a line break")),
            c => part.push(c),
        }
    }
    parts.push(part);
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (name, address) = match p.rsplit_once('<') {
                Some((name, rest)) => (name.trim(), rest.trim_end_matches('>').trim()),
                None => ("", p),
            };
            address.parse::<lettre::Address>().map_err(|_| Error::new(format!("“{p}” is not an email address")))?;
            Ok((name.to_string(), address.to_string()))
        })
        .collect()
}

/// A message ready for the wire: its bytes, its id and everyone who should receive it.
pub struct Built {
    pub raw: Vec<u8>,
    pub message_id: String,
    pub recipients: Vec<(String, String)>,
}

pub fn build(account: &Account, draft: &Draft) -> Result<Built> {
    let (to, cc, bcc) = (addresses(&draft.to)?, addresses(&draft.cc)?, addresses(&draft.bcc)?);
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(Error::new("Add at least one recipient"));
    }
    let domain = account.email.rsplit_once('@').map_or("localhost", |x| x.1);
    let message_id = format!("{}@{domain}", crate::random_hex::<16>()?);
    let list = |a: &[(String, String)]| -> Vec<(String, String)> { a.to_vec() };
    let clean = |s: &str| s.replace(['\r', '\n'], " ");
    let mut m = MessageBuilder::new()
        .message_id(message_id.clone())
        .from((account.name.clone(), account.email.clone()))
        .subject(clean(&draft.subject));
    if !to.is_empty() {
        m = m.to(list(&to));
    }
    if !cc.is_empty() {
        m = m.cc(list(&cc));
    }
    if let Some(id) = &draft.in_reply_to {
        m = m.in_reply_to(clean(id));
    }
    if !draft.references.is_empty() {
        m = m.references(draft.references.iter().map(|r| clean(r)).collect::<Vec<_>>());
    }
    m = m.text_body(draft.text.clone());
    if !draft.html.is_empty() {
        let (html, _) = content::sanitize(&draft.html, &Default::default(), None);
        m = m.html_body(format!("<!doctype html><html><body>{html}</body></html>"));
    }
    for a in &draft.attachments {
        let bytes = BASE64.decode(&a.data).map_err(|_| Error::new("An attachment is damaged"))?;
        let mime = if a.mime.contains('/') && !a.mime.contains(['\r', '\n']) { a.mime.clone() } else { "application/octet-stream".into() };
        m = m.attachment(mime, content::safe_name(&a.name), bytes);
    }
    if let Some(calendar) = &draft.calendar {
        m = m.attachment("text/calendar; method=REPLY; charset=utf-8", "invite.ics", calendar.clone().into_bytes());
    }
    let raw = m.write_to_vec()?;
    let recipients = to.into_iter().chain(cc).chain(bcc).collect();
    Ok(Built { raw, message_id, recipients })
}

fn mechanisms(account: &Account) -> Vec<Mechanism> {
    match account.auth {
        Auth::Password => vec![Mechanism::Plain, Mechanism::Login],
        _ => vec![Mechanism::Xoauth2],
    }
}

/// An encrypted connection to a server on this computer, whose certificate we check ourselves
/// (the pinned one, as for IMAP).
#[derive(Debug)]
struct Local {
    /// After STARTTLS the server does not greet again, but the SMTP client waits for a greeting.
    greeting: &'static [u8],
    stream: net::Stream,
}

impl AsyncRead for Local {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.greeting.is_empty() {
            return Pin::new(&mut self.stream).poll_read(cx, buf);
        }
        let n = self.greeting.len().min(buf.remaining());
        buf.put_slice(&self.greeting[..n]);
        self.greeting = &self.greeting[n..];
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Local {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

impl AsyncTokioStream for Local {
    fn peer_addr(&self) -> std::io::Result<std::net::SocketAddr> {
        Ok((std::net::Ipv4Addr::LOCALHOST, 0).into())
    }
}

/// Signs in to a local server over TLS and, with `message`, hands it over.
async fn local(account: &Account, secret: &Secret, pin: Option<&[u8]>, message: Option<(&lettre::address::Envelope, &[u8])>) -> Result<()> {
    let exchange = async {
        let stream = net::connect_smtp(&account.smtp, &mut pin.map(<[u8]>::to_vec)).await?;
        let greeting: &[u8] = if account.smtp.security == Security::Starttls { b"220 local\r\n" } else { b"" };
        let mut connection =
            AsyncSmtpConnection::connect_with_transport(Box::new(Local { greeting, stream }), &ClientId::default()).await?;
        connection.auth(&mechanisms(account), &Credentials::new(account.username.clone(), secret.0.clone())).await?;
        if let Some((envelope, raw)) = message {
            connection.send(envelope, raw).await?;
        }
        let _ = connection.quit().await;
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(120), exchange).await.map_err(|_| Error::new("The sending server did not answer"))?
}

fn transport(account: &Account, secret: &Secret) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
    let server = &account.smtp;
    let local = net::is_local(&server.host);
    if server.security == Security::Plain && !local {
        return Err(Error::new("An unencrypted connection is only allowed to a server on this computer"));
    }
    let parameters = || TlsParameters::new_rustls(server.host.clone());
    let tls = match server.security {
        Security::Tls => Tls::Wrapper(parameters()?),
        Security::Starttls => Tls::Required(parameters()?),
        Security::Plain => Tls::None,
    };
    let mechanisms = mechanisms(account);
    Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(server.host.clone())
        .port(server.port)
        .tls(tls)
        .credentials(Credentials::new(account.username.clone(), secret.0.clone()))
        .authentication(mechanisms)
        .timeout(Some(std::time::Duration::from_secs(60)))
        .build())
}

fn has_own_certificate(account: &Account) -> bool {
    account.smtp.security != Security::Plain && net::is_local(&account.smtp.host)
}

pub async fn check(account: &Account, secret: &Secret, pin: Option<&[u8]>) -> Result<()> {
    sign_in(account, secret, pin).await.map_err(|e| if e.0.contains("(535)") { sync::refusal(&account.smtp.host, &e.0) } else { e })
}

async fn sign_in(account: &Account, secret: &Secret, pin: Option<&[u8]>) -> Result<()> {
    if has_own_certificate(account) {
        return local(account, secret, pin, None).await;
    }
    let ok = transport(account, secret)?.test_connection().await?;
    if ok { Ok(()) } else { Err(Error::new("The sending server did not accept the connection")) }
}

pub async fn deliver(account: &Account, secret: &Secret, pin: Option<&[u8]>, built: &Built) -> Result<()> {
    let parse = |a: &str| a.parse::<lettre::Address>().map_err(|_| Error::new("Bad address"));
    let recipients = built.recipients.iter().map(|r| parse(&r.1)).collect::<Result<Vec<_>>>()?;
    let envelope =
        lettre::address::Envelope::new(Some(parse(&account.email)?), recipients).map_err(|e| Error::new(format!("Sending failed: {e}")))?;
    if has_own_certificate(account) {
        return local(account, secret, pin, Some((&envelope, &built.raw))).await;
    }
    transport(account, secret)?.send_raw(&envelope, &built.raw).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_becomes_a_message_without_leaking_blind_copies() {
        let account = Account { email: "me@example.com".into(), name: "Me".into(), ..Default::default() };
        let draft = Draft {
            to: "\"Doe, Jane\" <jane@example.com>, bo@example.com".into(),
            bcc: "secret@example.com".into(),
            subject: "Hi\r\nBcc: evil@example.com".into(),
            text: "hello".into(),
            html: "<p onclick=x>hello</p>".into(),
            attachments: vec![Attach { name: "a.txt".into(), mime: "text/plain".into(), data: BASE64.encode("data") }],
            ..Default::default()
        };
        let built = build(&account, &draft).expect("built");
        let text = String::from_utf8_lossy(&built.raw);
        assert_eq!(built.recipients.len(), 3);
        assert_eq!(built.recipients[0].0, "Doe, Jane");
        assert!(!text.contains("secret@example.com") && !text.contains("\r\nBcc:") && !text.contains("onclick"), "{text}");
        assert!(addresses("not an address").is_err() && addresses("a@b.c\r\nRCPT").is_err());
    }
}
