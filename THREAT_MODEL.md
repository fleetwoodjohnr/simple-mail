# Threat model

## Defended against

| Threat | Defence |
|---|---|
| A hostile message running code or reading other mail | Sanitizer, and a content policy that forbids all scripts in the message frame; no app permissions in the window |
| Tracking pixels | Remote content blocked by default |
| A message making the app contact your router or local services | Picture and unsubscribe requests go to public addresses only |
| Phishing links and spoofed senders | Real address shown, mismatch warning, sender-check banner (from your server's results) |
| Interception on the network | TLS with system certificate checks, no downgrade |
| Another user or a stolen disk reading your mail | Encrypted database, key in the keyring |
| A tampered or rolled-back update | Signatures, version and expiry checks |

## Not defended against

- Anyone or any program running as you while your keyring is unlocked. It can read what the app can.
- A compromised mail provider. Mail is not end-to-end encrypted (no PGP or S/MIME).
- Attachments you save and open yourself. The app warns about risky types but does not scan files.
- SPF, DKIM and DMARC are not checked by the app; it shows what your server recorded, which a
  server that does not strip forged headers could get wrong.
- Temporary files, swap and hibernation images made by the operating system.
- DNS rebinding against the picture proxy: the name is checked, then resolved again to fetch. It can
  only request an image and discards anything that is not one.
