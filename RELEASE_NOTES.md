Fixes Simple Mail disappearing on Fedora. Fedora has an unrelated developer library that is also
called simple-mail, with a higher version number, and system updates replaced the app with it.

**If the app disappeared:** download the rpm below and install it with `sudo dnf install ./` and the
file's name. Your mail and settings are still there. Windows, macOS, Debian and
Ubuntu were not affected.

**Before you start**
- Gmail, iCloud, Yahoo, AOL, Fastmail and Zoho need an app password. Outlook and Microsoft 365 need
  a free Microsoft app registration; the Add account window shows the steps.
- Tested against local IMAP, SMTP and CalDAV test servers on Linux. **Not yet tried against real
  Gmail, Microsoft, iCloud or other provider accounts**, nor against real Google Calendar or
  Microsoft calendars.
- Windows and macOS builds are unsigned (ad-hoc on macOS), built and unit-tested by CI, and not
  tried on real machines. Windows: More info, Run anyway. macOS: right-click, Open.

**Which file**
AppImage (any recent Linux), rpm (Fedora, openSUSE), deb (Debian, Ubuntu), pkg.tar.zst (Arch),
flatpak (older or unusual Linux), -setup.exe (Windows), dmg (macOS).
