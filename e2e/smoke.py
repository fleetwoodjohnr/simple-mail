"""The real app against the test servers: add an account, read, search, reply, archive, make a rule,
answer an invitation, add a calendar. Run through e2e/run.sh."""
import email, http.server, imaplib, os, sys, threading, time, urllib.request

from wd import Session, ENTER, ESCAPE

app, shots, home = sys.argv[1:4]
ME = "me@example.test"

# Anything in a message that reaches out to the network lands here.
hits = []


class Trap(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        hits.append(self.path)
        self.send_response(404)
        self.end_headers()

    do_POST = do_GET

    def log_message(self, *a):
        pass


trap = http.server.ThreadingHTTPServer(("127.0.0.1", 8765), Trap)
threading.Thread(target=trap.serve_forever, daemon=True).start()


def button(name):
    return f"//button[@aria-label={name!r} or normalize-space()={name!r}]"


def field(label):
    return f"//label[span[normalize-space()={label!r}]]//*[self::input or self::textarea or self::select]"


def row(subject):
    return f"//*[@role='option'][.//div[contains(normalize-space(), {subject!r})]]"


def folder(label):
    return f"//nav//button[.//span[normalize-space()={label!r}]]"


def item(text):
    return f"//*[@role='menuitem'][normalize-space()={text!r}]"


def context(s, xpath):
    element = {"element-6066-11e4-a52e-4f735466cecf": s.wait(xpath)}
    s.js("const r = arguments[0].getBoundingClientRect(); arguments[0].dispatchEvent(new MouseEvent('contextmenu', {bubbles: true, cancelable: true, clientX: r.x + 20, clientY: r.y + 10}))", element)


def keys(s, text):
    actions = []
    for c in text:
        actions += [{"type": "keyDown", "value": c}, {"type": "keyUp", "value": c}]
    s.req("POST", s.s + "/actions", {"actions": [{"type": "key", "id": "keys", "actions": actions}]})
    time.sleep(0.5)


def gone(s, xpath, timeout=30):
    end = time.time() + timeout
    while s.els(xpath):
        if time.time() > end:
            s.shot("timeout")
            raise SystemExit(f"still there: {xpath}")
        time.sleep(0.3)


def choose(s, xpath, value):
    s.js("const e = arguments[0]; Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, arguments[1]); e.dispatchEvent(new Event('change', {bubbles: true}))",
         {"element-6066-11e4-a52e-4f735466cecf": s.wait(xpath)}, value)


def until(what, test, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        found = test()
        if found:
            return found
        time.sleep(0.5)
    raise SystemExit(f"timed out: {what}")


def inbox_of(user, password=None, folder="INBOX"):
    box = imaplib.IMAP4("127.0.0.1", 3143)
    try:
        box.login(user, password or user)
    except imaplib.IMAP4.error:
        return []  # no mail has been delivered to them yet
    if box.select(f'"{folder}"')[0] != "OK":
        return []
    out = []
    for number in box.search(None, "ALL")[1][0].split():
        out.append(email.message_from_bytes(box.fetch(number, "(BODY.PEEK[])")[1][0][1]))
    # GreenMail can never delete a folder that someone left open when they logged out.
    box.close()
    box.logout()
    return out


s = Session(app, shots)
try:
    # ---------- add an account ----------
    s.wait(button("Gmail"))
    s.shot("00-welcome")
    # A Gmail password that can't be an app password is pointed out before it is tried.
    s.click(button("Gmail"))
    s.type_into(field("App password"), "Summer2026!")
    s.wait("//*[contains(text(), 'exactly 16 letters')]")
    s.shot("00-gmail")
    s.click(button("All providers"))
    s.click(button("Other"))
    s.type_into(field("Email address"), ME)
    s.type_into(field("Your name"), "Me Tester")
    s.type_into(field("Password"), "secret")
    s.shot("01-add-account")
    s.click(button("Continue"))
    s.type_into(field("Incoming server (IMAP)"), "127.0.0.1")
    hosts = ["Incoming server (IMAP)", "Outgoing server (SMTP)"]
    s.type_into(field("Outgoing server (SMTP)"), "127.0.0.1")
    for n, port in ((1, "3143"), (2, "3025")):
        s.type_into(f"({field('Port')})[{n}]", port)
        choose(s, f"({field('Security')})[{n}]", "plain")
    s.click(button("Add account"))

    # ---------- the inbox ----------
    s.wait(row("Verify your account"))
    s.wait(row("Lunch on Friday?"))
    s.shot("02-inbox")

    # With one account there, adding another is a dialog with the same steps.
    s.click("//button[@aria-label='Add an account']")
    s.wait("//*[@role='dialog']//button[@aria-label='Gmail']")
    s.shot("02-add-another")
    s.click("//*[@role='dialog']//button[@aria-label='Gmail']")
    s.wait("//*[@role='dialog']//button[normalize-space()='All providers']")
    s.shot("02-add-another-gmail")
    s.click("//div[@role='dialog']//button[@aria-label='Close']")

    # ---------- a hostile message ----------
    s.click(row("Verify your account"))
    frame = s.wait("//iframe[@title='Message']")
    s.wait("//*[contains(., 'Remote pictures are hidden')]")
    time.sleep(1.5)
    s.shot("03-hostile")
    assert s.js("return !window.__owned && document.title !== 'owned'"), "script from a message ran"
    markup = s.js("return document.querySelector('iframe').contentDocument.documentElement.outerHTML")
    for bad in ("<script", "onerror", "<form", "http-equiv=\"refresh\""):
        assert bad not in markup, bad
    # The second line of defence: even markup the sanitizer missed could not run.
    s.js("const d = document.querySelector('iframe').contentDocument; const script = d.createElement('script'); script.textContent = 'top.__owned = 1'; d.body.appendChild(script);"
         "d.body.insertAdjacentHTML('beforeend', '<img id=\"probe\" src=\"data:x\" onerror=\"top.__owned = 1\">')")
    time.sleep(1)
    assert s.js("return !window.__owned"), "the frame's content policy let a script run"
    s.js("document.querySelector('iframe').contentDocument.getElementById('probe').remove()")
    assert not hits, f"the message reached out: {hits}"

    def click_in_message(text):
        s.req("POST", s.s + "/frame", {"id": {"element-6066-11e4-a52e-4f735466cecf": frame}})
        e = s.wait(f"//a[normalize-space()={text!r}]")
        s.req("POST", f"{s.s}/element/{e}/click", {})
        s.req("POST", s.s + "/frame", {"id": None})
        time.sleep(0.8)

    click_in_message("www.mybank.com")
    s.wait("//*[contains(., 'This link goes somewhere else')]")
    s.shot("04-misleading-link")
    s.click("//div[@role='dialog']//button[normalize-space()=\"Don't open\"]")
    assert not hits, f"a link was followed: {hits}"
    # Even when the person asks for pictures, addresses on this computer are never fetched.
    s.click(button("Show"))
    time.sleep(2)
    assert not hits, f"the picture proxy reached a local address: {hits}"

    # ---------- search ----------
    s.type_into("//input[@aria-label='Search mail']", "from:ann invoice")
    s.wait(row("Invoice 4021"))
    gone(s, row("Lunch on Friday?"))
    s.shot("05-search")
    s.type_into("//input[@aria-label='Search mail']", "")
    s.wait(row("Lunch on Friday?"))

    # ---------- attachment ----------
    s.click(row("Invoice 4021"))
    s.click("//button[.//span[normalize-space()='invoice-4021.pdf']]")
    until("the attachment in Downloads", lambda: os.path.exists(os.path.join(home, "Downloads/invoice-4021.pdf")))

    # ---------- reply ----------
    s.click(row("Lunch on Friday?"))
    s.wait("//iframe[@title='Message']")
    s.click(button("Reply"))
    editor = s.wait("//*[@aria-label='Message' and @contenteditable='true']")
    # The reply is ready for typing above the quote, without a click.
    keys(s, "Yes, Friday works.")
    s.shot("06-reply")
    s.click("//div[@aria-label='New message']//button[normalize-space()='Send']")
    sent = until("the reply to reach Bob", lambda: inbox_of("bob@example.test"), 60)[-1]
    assert sent["Subject"] == "Re: Lunch on Friday?" and sent["In-Reply-To"], sent.items()
    words = next(p for p in sent.walk() if p.get_content_type() == "text/plain").get_payload(decode=True).decode()
    assert "Friday works" in words and words.index("Friday works") < words.index("Are you free"), words

    # ---------- archive and undo ----------
    s.click(row("Invoice 4021"))
    keys(s, "e")
    gone(s, row("Invoice 4021"))
    keys(s, "z")
    s.wait(row("Invoice 4021"))
    s.click(row("Invoice 4021"))
    keys(s, "e")
    gone(s, row("Invoice 4021"))
    until("the archive on the server", lambda: any(m["Subject"] == "Invoice 4021" for m in inbox_of(ME, "secret", "Archive")), 60)

    # ---------- a rule ----------
    MINE = "//button[@role='radio'][starts-with(normalize-space(), 'My rules')]"
    s.click(folder("Rules"))
    s.wait("//section[@aria-label='Rules']//h2[normalize-space()='What is in the inbox']")
    s.shot("07-suggestions")
    s.click(button("New rule"))
    s.type_into("//input[@aria-label='Value']", "news@letters.example")
    s.click(button("Preview"))
    s.wait("//*[contains(., 'Matches 6 messages')]")
    s.shot("07-rule")
    s.click(button("Save rule"))
    s.wait("//*[contains(., 'Rule saved and applied to 6 messages')]")
    s.click(folder("Inbox"))
    gone(s, row("Weekly digest"))
    # What a rule did to existing mail can be taken back, then done again by running the rules.
    s.click(button("Undo"))
    s.wait(row("Weekly digest"))
    for again in (True, False):
        s.click(folder("Rules"))
        s.click(MINE)
        s.wait("//*[contains(@aria-label, 'Enable')]")
        s.click(button("Run rules now"))
        s.wait("//div[@role='dialog']//*[@role='status'][normalize-space()='Will change 6 messages']")
        s.shot("07-run-rules")
        s.click("//div[@role='dialog']//button[normalize-space()='Run']")
        s.wait("//*[contains(., 'Rules applied to 6 messages')]")
        s.click(folder("Inbox"))
        gone(s, row("Weekly digest"))
        if again:
            s.click(button("Undo"))
            s.wait(row("Weekly digest"))

    # ---------- saved views ----------
    s.click(button("Unread"))
    s.wait("//button[normalize-space()='Unread' and @aria-pressed='true']")
    s.click(button("Save as a view"))
    s.type_into(field("View name"), "To read")
    s.shot("07-new-view")
    s.click(button("Save view"))
    s.wait(folder("To read"))
    s.wait("//section[@aria-label='Messages']//h1[normalize-space()='To read']")
    # A view that was changed can be saved again.
    s.click(button("Important"))
    s.wait("//*[contains(., 'This view has changed')]")
    s.shot("07-view-changed")
    s.click(button("Save changes"))
    gone(s, "//*[normalize-space()='This view has changed']")
    s.click(folder("Inbox"))
    s.wait("//button[normalize-space()='Unread' and @aria-pressed='false']")
    s.click(folder("To read"))
    s.wait("//button[normalize-space()='Important' and @aria-pressed='true']")
    context(s, folder("To read"))
    s.click(item("Rename…"))
    s.type_into(field("View name"), "Must read")
    s.click(button("Rename"))
    s.wait(folder("Must read"))
    context(s, folder("Must read"))
    s.click(item("Delete"))
    gone(s, folder("Must read"))
    s.click(button("Undo"))
    s.wait(folder("Must read"))
    context(s, folder("Must read"))
    s.click(item("Delete"))
    gone(s, folder("Must read"))

    # ---------- the inbox report ----------
    s.click(folder("Inbox report"))
    s.wait("//section[@aria-label='Inbox report']//h1")
    s.click("//button[@role='radio'][normalize-space()='Everything']")
    s.wait("//section[@aria-label='Inbox report']//h2")
    time.sleep(1)
    s.shot("08-report")
    phish = "//section[@aria-label='Important']//button[contains(., 'Verify your account')]"
    assert not s.els(phish), "an urgent-sounding fraud is rated important"
    s.click(folder("Inbox"))

    # ---------- writing ----------
    s.click(button("New message"))
    s.click("//input[@aria-label='To']")
    keys(s, "Bob Jones <bob@example.test>, not-an-address,")
    s.wait("//button[@aria-label='Remove Bob Jones']")
    s.wait("//*[contains(., 'is not an email address')]")
    s.click("//button[@aria-label='Remove not-an-address']")
    s.type_into("//input[@aria-label='Subject']", "Plans for the week")
    s.click("//*[@aria-label='Message' and @contenteditable='true']")
    keys(s, "Some words that must stay.")
    s.shot("08-compose")
    s.click(button("Minimise message"))
    s.shot("08-compose-minimised")
    s.click(button("Restore"))
    s.click(button("Expand"))
    assert "must stay" in s.js("return document.querySelector('[contenteditable=true]').innerText"), "the text was lost"
    s.wait("//*[@role='status'][normalize-space()='Saved in Drafts']")
    s.shot("08-compose-expanded")
    s.click(button("Discard"))
    gone(s, "//div[@aria-label='New message']")

    # ---------- calendar ----------
    s.click("//button[@role='tab'][normalize-space()='Calendar']")
    s.click(button("Add a calendar"))
    s.type_into("//input[@aria-label='Server address']", "http://127.0.0.1:5232/")
    s.type_into("//input[@aria-label='User name']", "me")
    s.type_into("//input[@aria-label='Password']", "x")
    s.click("//form[.//input[@aria-label='Server address']]//button[normalize-space()='Add']")
    s.wait("//*[contains(., 'Calendars added')]")
    s.click("//div[@role='dialog']//button[@aria-label='Close']")

    s.click("//button[@role='tab'][normalize-space()='Mail']")
    s.click(row("Invitation: Planning session"))
    s.wait("//*[contains(., 'Organised by ann@example.test')]")
    assert not s.els("//button[.//span[starts-with(normalize-space(), 'attachment-')]]"), "the invitation also shows as a file"
    s.shot("08-invitation")
    s.click(button("Accept"))
    s.wait("//*[contains(., 'You answered: Accepted')]")
    answer = until("the answer to reach Ann", lambda: [m for m in inbox_of("ann@example.test") if (m["Subject"] or "").startswith("Accepted")], 60)[-1]
    assert any(p.get_content_type() == "text/calendar" for p in answer.walk())

    s.click("//button[@role='tab'][normalize-space()='Calendar']")
    s.wait("//button[contains(., 'Planning session')]")
    s.click(button("New event"))
    s.type_into("//input[@aria-label='Title']", "Dentist")
    s.click("//div[@role='dialog']//button[normalize-space()='Save']")
    s.wait("//button[contains(., 'Dentist')]")

    def on_server():
        auth = {"Authorization": "Basic bWU6eA=="}
        with urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:5232/me/personal/", headers=auth), timeout=10) as r:
            return r.read().decode()

    until("the events on the calendar server", lambda: "SUMMARY:Dentist" in on_server() and "SUMMARY:Planning session" in on_server())
    s.shot("09-calendar-month")
    s.click("//button[@role='radio'][normalize-space()='Week']")
    s.shot("10-calendar-week")

    # ---------- folders ----------
    s.click("//button[@role='tab'][normalize-space()='Mail']")
    # A folder named after a sender comes with a rule to fill it.
    s.click("//nav//button[.//span[normalize-space()='New folder']]")
    s.type_into(field("Folder name"), "Ann")
    s.shot("10-new-folder")
    s.click(button("Create folder"))
    s.click(button("See suggested rules"))
    s.wait("//*[contains(., 'name matches your Ann folder')]")
    s.shot("10-suggestion")
    s.click("//li[.//p[contains(., 'name matches your Ann folder')]]//input[@type='checkbox']")
    s.click(button("Add and run"))
    until("Ann's mail in the new folder", lambda: any(m["Subject"] == "Invitation: Planning session" for m in inbox_of(ME, "secret", "Ann")), 60)
    # A rule can name a folder that doesn't exist yet, and one inside another.
    s.click(button("New rule"))
    s.type_into("//input[@aria-label='Value']", "bob@example.test")
    choose(s, "//select[@aria-label='Action']", "move")
    s.type_into("//input[@aria-label='Folder']", "People/Bob")
    s.wait("//*[contains(., 'is a new folder')]")
    s.click(button("Save rule"))
    gone(s, "//div[@role='dialog']")
    until("Bob's mail in the nested folder", lambda: any(m["Subject"] == "Lunch on Friday?" for m in inbox_of(ME, "secret", "People.Bob")), 60)
    s.click("//nav//button[.//span[normalize-space()='People / Bob']]")
    s.wait(row("Lunch on Friday?"))
    s.shot("10-folders")

    # ---------- renaming and deleting folders ----------
    context(s, folder("People / Bob"))
    s.click(item("Rename…"))
    s.type_into(field("Folder name"), "People/Robert")
    s.click(button("Rename"))
    s.wait(folder("People / Robert"))
    until("the renamed folder with its mail", lambda: any(m["Subject"] == "Lunch on Friday?" for m in inbox_of(ME, "secret", "People.Robert")), 60)
    s.wait(row("Lunch on Friday?"))
    context(s, folder("Ann"))
    s.click(item("Delete…"))
    s.shot("10-delete-folder")
    s.click(button("Delete folder"))
    gone(s, folder("Ann"))
    until("the deleted folder's mail in Trash", lambda: any(m["Subject"] == "Invitation: Planning session" for m in inbox_of(ME, "secret", "Trash")), 60)
    assert not inbox_of(ME, "secret", "Ann"), "the folder is still on the server"

    # ---------- a rule that files and tags ----------
    s.click(folder("Rules"))
    s.click(MINE)
    s.wait("//section[@aria-label='Rules']//li[contains(., 'People / Robert')]")
    assert s.els("//button[@role='switch' and @aria-checked='false']"), "the rule for the deleted folder is still on"
    s.click(button("New rule"))
    s.type_into("//input[@aria-label='Value']", "security")
    choose(s, "//select[@aria-label='Action']", "move")
    s.type_into("//input[@aria-label='Folder']", "Alerts")
    s.click("//div[@role='dialog']//button[normalize-space()='Action']")
    choose(s, "(//select[@aria-label='Action'])[2]", "tag")
    s.type_into("//input[@aria-label='Tag']", "urgent")
    s.shot("10-file-and-tag")
    s.click(button("Save rule"))
    gone(s, "//div[@role='dialog']")
    s.click(folder("urgent"))
    s.wait(row("Verify your account") + "//span[normalize-space()='urgent']")
    s.click(folder("Alerts"))
    s.wait(row("Verify your account"))

    # ---------- tags, filters and groups ----------
    s.click(folder("Archive"))
    s.click(row("Invoice 4021"))
    s.click(button("Tag"))
    s.click(item("New tag…"))
    s.type_into(field("Tag name"), "finance")
    s.click(button("Create tag"))
    s.wait(row("Invoice 4021") + "//span[normalize-space()='finance']")
    s.click(button("More filters"))
    choose(s, "//select[@aria-label='Filter by tag']", "finance")
    gone(s, row("Weekly digest"))
    s.wait(row("Invoice 4021"))
    s.click(button("Clear"))
    s.wait(row("Weekly digest"))
    s.click(button("More filters"))
    s.click(button("With attachments"))
    s.shot("10-filters")
    gone(s, row("Weekly digest"))
    s.wait(row("Invoice 4021"))
    s.click(button("Clear"))
    choose(s, "//select[@aria-label='Group by']", "sender")
    s.wait("//section[@aria-label='Messages']//h3[normalize-space()='News Weekly']")
    s.shot("10-grouped")
    s.click("//button[@aria-label='Select all in News Weekly']")
    s.wait("//*[normalize-space()='6 selected']")
    s.click(button("Clear selection"))
    choose(s, "//select[@aria-label='Group by']", "tag")
    s.wait("//section[@aria-label='Messages']//h3[normalize-space()='finance']")
    s.wait("//section[@aria-label='Messages']//h3[normalize-space()='No tag']")
    s.shot("10-grouped-tags")
    choose(s, "//select[@aria-label='Group by']", "none")

    # ---------- palette, settings, dark mode ----------
    s.click("//button[@role='tab'][normalize-space()='Mail']")
    s.click(button("Settings"))
    choose(s, "//select[@aria-label='Appearance']", "dark")
    s.shot("11-settings-dark")
    keys(s, ESCAPE)
    s.click("//nav//button[.//span[normalize-space()='People / Robert']]")
    s.click(row("Lunch on Friday?"))
    time.sleep(1)
    s.shot("12-reader-dark")
    s.click(folder("Inbox report"))
    s.click("//button[@role='radio'][normalize-space()='Everything']")
    time.sleep(1)
    s.shot("13-report-dark")
    s.click(folder("Rules"))
    time.sleep(1)
    s.shot("13-rules-dark")
    s.click(folder("Archive"))
    s.click(button("Settings"))
    choose(s, "//select[@aria-label='Message list']", "compact")
    keys(s, ESCAPE)
    s.click(row("Invoice 4021"))
    time.sleep(1)
    s.shot("14-compact-dark")
    s.click(button("Settings"))
    choose(s, "//select[@aria-label='Message list']", "spacious")
    choose(s, "//select[@aria-label='Appearance']", "light")
    keys(s, ESCAPE)
    time.sleep(1)
    s.shot("15-reader-light")
    s.window(940, 640)
    time.sleep(1)
    s.shot("16-narrow")
    assert not hits, f"something reached out: {hits}"
    print("smoke: ok")
except BaseException:
    s.shot("failure")
    raise
finally:
    s.close()
