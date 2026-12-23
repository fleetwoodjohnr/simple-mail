//! A server on this computer with its own certificate (as Proton Bridge has): remembered on first
//! use, required afterwards, for both IMAP and SMTP. Needs the test server:
//!   e2e/servers.sh start && cargo test -p simple-mail-core --test local_tls -- --ignored

use simple_mail_core::model::{Account, Security, Server};
use simple_mail_core::send;
use simple_mail_core::sync::{self, Secret};

/// Stopped when the test ends, however it ends.
struct Front(std::process::Child);

impl Drop for Front {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn front() -> Front {
    use std::io::BufRead;
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../e2e/starttls.py");
    let mut child = std::process::Command::new("python3").arg(script).stdout(std::process::Stdio::piped()).spawn().expect("python3");
    let mut ready = String::new();
    std::io::BufReader::new(child.stdout.take().expect("piped")).read_line(&mut ready).expect("started");
    Front(child)
}

async fn pinned(imap: Server, smtp: Server) {
    let account = Account { email: "me@example.test".into(), username: "me@example.test".into(), imap, smtp, ..Default::default() };
    let secret = Secret("secret".into());

    let mut pin = None;
    sync::login(&account, &secret, &mut pin).await.expect("first IMAP sign-in");
    assert!(pin.is_some(), "the certificate is remembered");
    sync::login(&account, &secret, &mut pin).await.expect("IMAP with the remembered certificate");
    send::check(&account, &secret, pin.as_deref()).await.expect("SMTP with the remembered certificate");
    let draft = send::Draft { to: "me@example.test".into(), subject: "pinned".into(), text: "hello".into(), ..Default::default() };
    let built = send::build(&account, &draft).expect("message");
    send::deliver(&account, &secret, pin.as_deref(), &built).await.expect("sending over the pinned connection");

    let mut other = pin.clone().expect("pin");
    let last = other.len() - 1;
    other[last] ^= 1;
    assert!(sync::login(&account, &secret, &mut Some(other.clone())).await.is_err(), "IMAP accepted another certificate");
    assert!(send::check(&account, &secret, Some(&other)).await.is_err(), "SMTP accepted another certificate");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the test mail server"]
async fn a_local_certificate_is_pinned() {
    let server = |port, security| Server { host: "127.0.0.1".into(), port, security };
    pinned(server(3993, Security::Tls), server(3465, Security::Tls)).await;
    let _front = front();
    pinned(server(3144, Security::Starttls), server(3587, Security::Starttls)).await;
}
