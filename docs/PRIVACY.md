# DesktopShepherd privacy policy

*Last updated: 23 December 2026*

DesktopShepherd organizes the icons on your Windows desktop. It is built to keep everything on
your computer.

## What DesktopShepherd collects

**Nothing.** DesktopShepherd has no analytics, no telemetry, no crash reporting, no accounts and no
advertising. It never sends anything about you, your computer or your files to its author or to
anyone else.

## What stays on your computer

Your boxes, settings and backups are saved in your Windows user profile, or in the program's own
folder for the portable copy. A small log file there helps with troubleshooting; it never leaves
your computer unless you choose to share it.

To start quickly, DesktopShepherd can also keep the pictures of your desktop icons and one blurred
copy of your wallpaper (for the Acrylic look) in the same folder. They stay on your computer. The
icon pictures can be turned off, and then deleted, in Settings > Desktop icons.

The Games box reads the lists of installed games that the game stores keep on your computer, and the
Shelf widget remembers where the files you drop on it are. Both stay on your computer.

## Optional online features

DesktopShepherd only goes online for features you turn on or add yourself. Each one connects
directly to the service named below, using Windows' own networking, and sends only what that
service needs to answer:

| Feature | Connects to | What is sent |
|---|---|---|
| **Weather widget** | Open-Meteo (open-meteo.com) | The place you chose for the forecast (its coordinates), and the place name you type when searching for it. |
| **Stocks & currency widget** (only once you add it and type symbols) | Yahoo Finance (query1.finance.yahoo.com), every 15, 30 or 60 minutes while the widget is shown | The symbols you chose (for example MSFT or EURUSD=X). Nothing else about you; like any website, Yahoo sees your internet address. |
| **Agenda widget** | The calendar links you add (for example a Google or Outlook calendar link) | A normal request for that calendar. The link must be https. |
| **Links widget, "Fetch site icons"** (off by default) | Each website you added to the widget | One request for that site's own icon (`/favicon.ico`), once; the small icon is kept in the program's data folder. Like any website, the site sees your internet address. |
| **Internet address** (System monitor, off by default) | api.ipify.org, at most every 30 minutes | A plain request. Like any website, the service sees your internet address in order to reply with it. |
| **Update checks** (off by default; not in the Microsoft Store version, which the Store updates) | GitHub (github.com) | A request for the latest release. When you choose to install it, the setup file, its checksum list and the list's signature are downloaded from GitHub and checked on your PC. |
| **Layout sync** (off by default) | Your own OneDrive folder | Your layout file is copied to your OneDrive, which you control. Agenda links are left out. |

These services have their own privacy policies. DesktopShepherd does not send them anything beyond
what is listed above.

## Wi-Fi name and location

The System monitor can show the name of the Wi-Fi network you are on (off by default). Windows
only gives that name to apps that have the **Location** permission. DesktopShepherd uses the
permission only to read the network's name. It never reads your location and never stores it.

## Children

DesktopShepherd collects no personal information from anyone, including children.

## Changes and contact

If this policy changes, the new version will be published here with a new date. Questions:
open an issue at https://github.com/radioactivetoy/DesktopShepherd/issues.
