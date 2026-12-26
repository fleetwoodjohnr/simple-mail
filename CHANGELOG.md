# Changelog

## 0.1.5

- Fixed: on Fedora, a system update could replace the app with an unrelated package. Fedora has a
  developer library that is also called simple-mail, with a higher version number (3.1.0), so dnf
  took it for an update. The rpm now always counts as newer. Mail and settings were not affected.

## 0.1.4

- A new, calmer look: more room, sender initials in colour, panels in place of borders. A compact
  message list is in Settings.
- Views: save a list with its account, filters and grouping, and rename, edit or delete it. Each
  account starts with one of its own (Gmail, Outlook and so on). One can open at start.
- More filters: read, important, needs my reply, people or mailing lists, sender, subject, age
  and size. They also work as search words. All mail is a new place to look.
- More grouping: month, company, account, importance, unread, people and lists. A whole group can
  be selected at once.
- Mail is rated important, normal or able to wait, with the reasons, on this computer. You can
  overrule it for a sender.
- Inbox report: what is important, what waits for your reply and what can wait, with the main
  sentences of each message.
- Run rules on mail already in the inbox: one or all of them, for one inbox or every inbox. It
  says how many messages change first, and one Undo takes it all back.
- Rule suggestions look through the whole inbox: companies, mailing lists, receipts,
  notifications and old newsletters, each with the number of messages it would sort.
- The compose window can be minimised and expanded, shows recipients as chips and marks addresses
  that can't be right.
- Fixed: a sender you allowed to show pictures was forgotten when a setting was changed.
- Fixed: a rule for any mailing list, with no name given, could not be saved.
- Fixed: when one rule moved a message, another rule could no longer mark it on the server.

## 0.1.3

- Rename and delete folders. A deleted folder's mail moves to Trash (on Gmail it stays in All
  Mail), and rules follow a rename or are turned off.
- Tags: your own, coloured, added by hand or by rules. Kept on this computer.
- Filter the inbox and any folder by unread, starred, attachment or tag.
- Group the list by date, sender or tag.
- "Label" in the message menu is now "Copy to", which is what it does.

## 0.1.2

- Create folders, including folders inside folders (`Work/Clients`).
- Rules suggested for filing: from mail already in your folders, from mail you move there, and
  for a folder named after a sender.
- A rule can name a new folder; it is created when the rule is saved.
- Fixed: a rule naming a subfolder or a folder with accented letters did nothing.
- Microsoft setup steps: a personal account first needs a free Azure account.

## 0.1.1

- A welcome page for the first run, and a step-by-step screen for each mail provider.
- A refused sign-in is explained in plain words, and a Gmail password that can't be an app
  password is pointed out before it is tried.
- Google Calendar setup: publish the consent screen, or Google ends the sign-in after 7 days.

## 0.1.0

First release: mail for Gmail, Microsoft, iCloud and any IMAP server, unified inbox, offline
search, rules and suggestions, calendar with invitations, background notifications, encrypted
storage and signed updates.
