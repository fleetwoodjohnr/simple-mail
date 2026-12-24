# Simple Mail

A fast, private email and calendar app for Linux, Windows and macOS. Your mail is stored on your
computer, encrypted. No telemetry, no account with us, no server in the middle.

## What it does

- Gmail, Outlook and Microsoft 365, iCloud, Yahoo, AOL, Fastmail, Zoho, GMX, Proton (through
  Bridge) and any IMAP/SMTP server.
- One inbox for every account, conversations, folders you can create, rename and delete, tags,
  drafts, signatures, templates,
  attachments, undo, undo send, send later, snooze, reminders when nobody replies, one-click
  unsubscribe.
- Views: a list with its account, filters and grouping, saved under a name of your own.
- An inbox report: what is important and why, who waits for your reply, and what can wait. It is
  worked out on your computer by plain rules, not by an AI service. The words it looks for, such
  as "deadline" or "payment", are English.
- Search as you type, offline: `from:` `to:` `subject:` `has:attachment` `is:unread` `is:important`
  `is:waiting` `is:list` `tag:work` `newer:7d` `older:30d` `larger:5` `before:2026-01-31` `after:`
  `in:sent`.
- Rules that sort mail as it arrives or, when you run them, mail already in the inbox.
  Suggestions come from what fills your inbox and what you do with it.
- Calendar with month, week, day and agenda views, invitations, reminders, CalDAV (iCloud,
  Fastmail and others), Microsoft, Google, and subscribed iCal addresses.
- Starts at login and stays in the tray, with notifications for new mail.
- Command palette (Ctrl+K) and keyboard shortcuts (press `?`), light and dark, eight accent colors.
- Signed updates from this repository's releases.

## Install

Download from [Releases](https://github.com/fleetwoodjohnr/simple-mail/releases).

| System | File |
|---|---|
| Any recent Linux | `.AppImage` (`chmod +x`, then run) |
| Fedora, openSUSE | `.rpm` |
| Debian, Ubuntu, Mint | `.deb` |
| Arch | `.pkg.tar.zst` |
| Older or unusual Linux | `.flatpak` |
| Windows 10 and 11 | `-setup.exe` |
| macOS | `.dmg` |

The AppImage, deb and rpm need glibc 2.35 or newer. Windows and macOS builds are not signed with a
paid developer certificate: Windows shows "unknown publisher" (More info, Run anyway), and macOS
needs right-click, Open the first time.

## Adding accounts

- **Gmail** needs an [app password](https://myaccount.google.com/apppasswords) (turn on 2-Step
  Verification first). iCloud, Yahoo, AOL, Fastmail and Zoho work the same way.
- **Outlook and Microsoft 365** sign in through the browser. Microsoft requires an app
  registration; the Add account window shows the four steps. Work and school accounts may need an
  administrator to approve it.
- **Proton** needs Proton Mail Bridge running.

### Google Calendar

Google does not accept app passwords for calendars. Either subscribe to the calendar's "secret
address in iCal format" (read-only), or create your own Google client ID for two-way sync
(Settings, Calendars shows how).

## Not included

Creating new email addresses, mobile apps, PGP and S/MIME, AI features.

## Build

Needs Rust, Node 24 and, on Linux, a C compiler, `make`, `webkit2gtk4.1-devel` and
`libayatana-appindicator-gtk3-devel`. OpenSSL is compiled into the app, which on Fedora also takes a
few Perl modules (only for building: the installed app and its updates don't use them):

```sh
sudo dnf install perl-FindBin perl-IPC-Cmd perl-Time-Piece
```

```sh
npm ci
npm test
cargo test --workspace
npx tauri build
```

`e2e/run.sh` drives the real app against throwaway mail and calendar servers (needs podman,
tauri-driver, WebKitWebDriver and Xvfb).

See [SECURITY.md](SECURITY.md) and [THREAT_MODEL.md](THREAT_MODEL.md). License: MIT or Apache-2.0.
