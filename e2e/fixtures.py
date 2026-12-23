"""Prepares a throwaway home and fills the test mail server.
    fixtures.py HOME
"""
import base64, json, os, smtplib, sys, time, urllib.request
from email.message import EmailMessage
from email.utils import formatdate

ME = "me@example.test"


def message(sender, subject, text, html=None, headers=(), age=0, ics=None):
    m = EmailMessage()
    m["From"], m["To"], m["Subject"] = sender, ME, subject
    m["Date"] = formatdate(time.time() - age)
    m["Message-ID"] = f"<{abs(hash((subject, age)))}@example.test>"
    for name, value in headers:
        m[name] = value
    m.set_content(text)
    if html:
        m.add_alternative(html, subtype="html")
    if ics:
        m.add_alternative(ics, subtype="calendar", params={"method": "REQUEST"})
    return m


HOSTILE = """<html><body><h2>Your account</h2>
<script>parent.document.title='owned'; top.__owned = 1</script>
<img src=x onerror="top.__owned = 1">
<img src="http://127.0.0.1:8765/pixel.gif" alt="tracker">
<style>body { background-image: url(http://127.0.0.1:8765/css.png) }</style>
<p><a href="http://127.0.0.1:8765/steal">www.mybank.com</a></p>
<p><a href="http://127.0.0.1:8765/plain">Read more</a></p>
<form action="http://127.0.0.1:8765/form"><input name="password"></form>
<meta http-equiv="refresh" content="0;url=http://127.0.0.1:8765/refresh">
</body></html>"""

INVITE = """BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//test//EN
METHOD:REQUEST
BEGIN:VEVENT
UID:planning-1@example.test
DTSTAMP:{stamp}
DTSTART:{start}
DTEND:{end}
SUMMARY:Planning session
LOCATION:Room 4
ORGANIZER:mailto:ann@example.test
ATTENDEE;RSVP=TRUE:mailto:me@example.test
END:VEVENT
END:VCALENDAR
"""


def seed():
    day = time.time() + 2 * 86400
    stamp = lambda t: time.strftime("%Y%m%dT%H%M%SZ", time.gmtime(t))
    mail = [message("News Weekly <news@letters.example>", f"Weekly digest {i}", "This week in gardening.",
                    headers=[("List-Id", "<weekly.letters.example>")], age=90000 - i * 60) for i in range(6)]
    mail += [
        message("Bob Stone <bob@example.test>", "Lunch on Friday?", "Are you free for lunch on Friday?\n\nBob", age=7200),
        message("Ann Hart <ann@example.test>", "Invoice 4021", "The invoice for March is attached.\n\nAnn", age=3600),
        message("Security <alerts@bank.example>", "Verify your account", "Please open the HTML version.", html=HOSTILE, age=1800),
        message("Ann Hart <ann@example.test>", "Invitation: Planning session", "You are invited.",
                ics=INVITE.format(stamp=stamp(time.time()), start=stamp(day), end=stamp(day + 3600)), age=600),
    ]
    mail[-3].add_attachment(b"%PDF-1.4 test", maintype="application", subtype="pdf", filename="invoice-4021.pdf")
    with smtplib.SMTP("127.0.0.1", 3025, timeout=30) as smtp:
        for m in mail:
            smtp.send_message(m)


def calendar():
    """Radicale starts with no calendars."""
    body = (b'<?xml version="1.0"?><c:mkcalendar xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">'
            b'<d:set><d:prop><d:displayname>Personal</d:displayname></d:prop></d:set></c:mkcalendar>')
    auth = "Basic " + base64.b64encode(b"me:x").decode()
    request = urllib.request.Request("http://127.0.0.1:5232/me/personal/", data=body, method="MKCALENDAR",
                                     headers={"Authorization": auth, "Content-Type": "application/xml"})
    urllib.request.urlopen(request, timeout=30).close()


if __name__ == "__main__":
    data = os.path.join(sys.argv[1], ".local/share/simple-mail")
    os.makedirs(data, mode=0o700, exist_ok=True)
    # No keyring in the test session: the app keeps its secrets in this file.
    with open(os.open(os.path.join(data, "secrets.json"), os.O_WRONLY | os.O_CREAT, 0o600), "w") as f:
        json.dump({}, f)
    os.makedirs(os.path.join(sys.argv[1], "Downloads"), exist_ok=True)
    seed()
    calendar()
