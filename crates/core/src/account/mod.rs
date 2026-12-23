//! Which servers an address uses, and signing in.

pub mod oauth;

use crate::model::{Account, Auth, Security, Server};
use crate::{Error, Result, net};

fn server(host: &str, port: u16, security: Security) -> Server {
    Server { host: host.into(), port, security }
}

fn domain(email: &str) -> Result<String> {
    email
        .rsplit_once('@')
        .filter(|(name, d)| !name.is_empty() && d.contains('.') && d.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-'))
        .map(|(_, d)| d.to_ascii_lowercase())
        .ok_or_else(|| Error::new("That is not an email address"))
}

/// Settings for the large providers. `provider` may be chosen by the person (a company domain
/// hosted by Google or Microsoft) or worked out from the address.
pub fn preset(provider: &str, email: &str) -> Option<Account> {
    use Security::{Starttls, Tls};
    let chosen = if provider.is_empty() {
        match domain(email).ok()?.as_str() {
            "gmail.com" | "googlemail.com" => "google",
            "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => "outlook",
            "icloud.com" | "me.com" | "mac.com" => "icloud",
            "yahoo.com" | "yahoo.co.uk" | "ymail.com" | "rocketmail.com" => "yahoo",
            "aol.com" => "aol",
            "fastmail.com" | "fastmail.fm" => "fastmail",
            "zoho.com" | "zohomail.com" => "zoho",
            "gmx.com" | "gmx.net" | "gmx.de" => "gmx",
            "proton.me" | "protonmail.com" | "pm.me" => "proton",
            _ => return None,
        }
    } else {
        provider
    };
    let (imap, smtp, auth, saves_sent) = match chosen {
        "google" => (server("imap.gmail.com", 993, Tls), server("smtp.gmail.com", 465, Tls), Auth::Password, true),
        "outlook" => (server("outlook.office365.com", 993, Tls), server("smtp-mail.outlook.com", 587, Starttls), Auth::Microsoft, true),
        "microsoft365" => (server("outlook.office365.com", 993, Tls), server("smtp.office365.com", 587, Starttls), Auth::Microsoft, true),
        "icloud" => (server("imap.mail.me.com", 993, Tls), server("smtp.mail.me.com", 587, Starttls), Auth::Password, false),
        "yahoo" => (server("imap.mail.yahoo.com", 993, Tls), server("smtp.mail.yahoo.com", 465, Tls), Auth::Password, true),
        "aol" => (server("imap.aol.com", 993, Tls), server("smtp.aol.com", 465, Tls), Auth::Password, true),
        "fastmail" => (server("imap.fastmail.com", 993, Tls), server("smtp.fastmail.com", 465, Tls), Auth::Password, false),
        "zoho" => (server("imap.zoho.com", 993, Tls), server("smtp.zoho.com", 465, Tls), Auth::Password, true),
        "gmx" => (server("imap.gmx.com", 993, Tls), server("mail.gmx.com", 587, Starttls), Auth::Password, false),
        "proton" => (server("127.0.0.1", 1143, Starttls), server("127.0.0.1", 1025, Starttls), Auth::Password, true),
        _ => return None,
    };
    Some(Account {
        email: email.into(),
        username: email.into(),
        provider: chosen.into(),
        auth,
        imap,
        smtp,
        saves_sent,
        ..Default::default()
    })
}

/// The CalDAV service that comes with a provider's mail account.
pub fn caldav_url(provider: &str) -> Option<&'static str> {
    match provider {
        "icloud" => Some("https://caldav.icloud.com/"),
        "fastmail" => Some("https://caldav.fastmail.com/"),
        "yahoo" => Some("https://caldav.calendar.yahoo.com/"),
        "gmx" => Some("https://caldav.gmx.net/"),
        "zoho" => Some("https://calendar.zoho.com/"),
        _ => None,
    }
}

/// Thunderbird's XML format for server settings. Only encrypted choices are taken.
fn parse_autoconfig(xml: &str, email: &str) -> Option<(Server, Server, String)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let (local, host) = email.split_once('@')?;
    let find = |tag: &str, kind: &str| {
        doc.descendants().filter(|n| n.has_tag_name(tag) && n.attribute("type") == Some(kind)).find_map(|n| {
            let text = |name: &str| n.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).map(str::trim);
            let security = match text("socketType")? {
                "SSL" => Security::Tls,
                "STARTTLS" => Security::Starttls,
                _ => return None,
            };
            let fill = |s: &str| s.replace("%EMAILADDRESS%", email).replace("%EMAILLOCALPART%", local).replace("%EMAILDOMAIN%", host);
            let found = server(&fill(text("hostname")?), text("port")?.parse().ok()?, security);
            // A directory entry must not point at this computer or a bare name.
            (!net::is_local(&found.host) && found.host.contains('.')).then(|| (found, fill(text("username").unwrap_or("%EMAILADDRESS%"))))
        })
    };
    let (imap, username) = find("incomingServer", "imap")?;
    let (smtp, _) = find("outgoingServer", "smtp")?;
    Some((imap, smtp, username))
}

/// Finds the servers for an address: the built-in list, the domain's own configuration file,
/// Mozilla's public database (sent only the domain), then the usual names.
pub fn discover(email: &str) -> Result<Account> {
    if let Some(account) = preset("", email) {
        return Ok(account);
    }
    let domain = domain(email)?;
    let base =
        |imap, smtp, username: String| Account { email: email.into(), username, provider: "imap".into(), imap, smtp, ..Default::default() };
    for url in [
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
        format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"),
        format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
    ] {
        let Ok(mut reply) = net::http(&url).get(&url).call() else { continue };
        if !reply.status().is_success() {
            continue;
        }
        let Ok(text) = reply.body_mut().with_config().limit(256 << 10).read_to_string() else { continue };
        if let Some((imap, smtp, username)) = parse_autoconfig(&text, email) {
            return Ok(base(imap, smtp, username));
        }
    }
    Ok(base(server(&format!("imap.{domain}"), 993, Security::Tls), server(&format!("smtp.{domain}"), 465, Security::Tls), email.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_and_directory_files_are_understood() {
        assert_eq!(preset("", "a@Gmail.com").map(|a| a.imap.host), Some("imap.gmail.com".into()));
        assert_eq!(preset("microsoft365", "a@corp.example").map(|a| a.auth), Some(Auth::Microsoft));
        assert!(preset("", "a@corp.example").is_none());
        assert!(domain("a@b/../c.d").is_err() && domain("nope").is_err());
        let xml = r#"<clientConfig><emailProvider><incomingServer type="imap"><hostname>imap.%EMAILDOMAIN%</hostname><port>143</port>
          <socketType>plain</socketType></incomingServer><incomingServer type="imap"><hostname>mail.%EMAILDOMAIN%</hostname><port>993</port>
          <socketType>SSL</socketType><username>%EMAILLOCALPART%</username></incomingServer><outgoingServer type="smtp">
          <hostname>smtp.x.example</hostname><port>587</port><socketType>STARTTLS</socketType></outgoingServer></emailProvider></clientConfig>"#;
        let (imap, smtp, user) = parse_autoconfig(xml, "ann@x.example").expect("parsed");
        assert_eq!((imap.host.as_str(), imap.port, smtp.port, user.as_str()), ("mail.x.example", 993, 587, "ann"));
        assert!(parse_autoconfig(&xml.replace("smtp.x.example", "127.0.0.1"), "ann@x.example").is_none());
    }
}
