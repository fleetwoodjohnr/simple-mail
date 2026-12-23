# Security

## Reporting a problem

Report it privately through
[GitHub security advisories](https://github.com/fleetwoodjohnr/simple-mail/security/advisories/new).
Please don't open a public issue for it.

## How your data is protected

- **On disk.** Mail, contacts, rules and calendars are in one SQLite database encrypted with
  SQLCipher. Its key is random and kept in the system keyring (Secret Service, Windows Credential
  Manager, macOS Keychain). Passwords and sign-in tokens are kept there too, never in the database
  or a settings file. **Without a keyring**, they go to `secrets.json`, readable only by your user,
  and the app says so: then anyone who can read your files can read your mail.
- **In transit.** TLS is required. Unencrypted connections are accepted only to a server on this
  computer. A local server's self-signed certificate (Proton Bridge) is remembered on first use and
  must match afterwards.
- **Messages.** HTML is cleaned in Rust, then shown in a sandboxed frame whose content policy forbids all
  scripts. Remote pictures are not loaded until you allow it; then the app fetches them itself,
  without cookies or referrer, and only from public internet addresses. Links open in your browser,
  after a warning when their text names a different site. Failed SPF, DKIM or DMARC checks and risky
  attachments are flagged. Attachments are saved, never opened by the app.
- **The window** has no file, shell or network access. It can only call the commands listed in
  `src-tauri/build.rs`.
- **Rules** never send or forward mail.
- **Updates** are verified against a signature made with a key that is not on GitHub or in CI.
  Older, expired or altered releases are refused.

## What leaves your computer

Only connections to: your mail and calendar servers; your provider's sign-in page; for an account
added with "Other", your domain and Mozilla's configuration database (the domain name only); GitHub
to check for updates (can be turned off); and pictures in messages, when you allow them.
