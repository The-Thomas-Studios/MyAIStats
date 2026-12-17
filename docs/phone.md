# Phone view

A read-only page with your usage for a phone on the same Wi-Fi or local network. Off by default;
turned on in **Settings → Network → Phone view** or in the first-run dialog, behind a consent
text.

## How it works

When it is on, the desktop app runs a small web server (`core::phone`) on port **47321** (can
be changed) on every IPv4 interface of the computer. It answers only peers with a local network
address: private IPv4 ranges (`10/8`, `172.16/12`, `192.168/16`), link-local and loopback, and
the IPv6 unique-local, link-local and loopback ranges. Anything else gets `403`. Only `GET` is
accepted, and only three paths exist: `/`, `/pair` and `/api/summary`.

**Pairing.** Under the switch, "Show QR code" makes a **one-time link**
`http://<computer's LAN address>:47321/pair?t=<token>` and shows it as a QR code. The token is 32
random bytes; it works once and expires after the **link lifetime** (5, 10, 30 or 60 minutes,
10 by default). Opening it gives the phone a **device key** (another 32 random bytes) in an
`HttpOnly`, `SameSite=Strict` cookie and redirects to `/`. The secret part of the link is never
shown as text on the desktop.

**Devices.** Settings lists paired devices by kind (iPhone, Android, iPad… from the browser's
user agent; nothing else of it is kept), when they were paired and last seen. Device keys are
valid for 30 days and are kept **in memory only, as SHA-256 hashes**: "Disconnect all devices",
turning the phone view off or quitting the app disconnects every device. At most 16 devices and
4 open links are kept.

**The page** is one self-contained HTML file (no outside requests; a strict
`Content-Security-Policy`, `no-store`, `X-Frame-Options: DENY`). It is laid out for phones and
shows, in the app's language and currency:

- spend and tokens today, this week and this month;
- the current limit windows with their reset times;
- spend per day over 30 days;
- top tools, models and projects over 30 days;
- the six most recent sessions.

It refreshes every minute while it is open. Nothing can be changed from it.

**Incognito applies.** The summary is built through the same commands as the desktop screens, so
with incognito on, project names, machine names and accounts are masked exactly as on screen.

## Security notes

- Traffic inside your network is plain HTTP: someone who can watch your Wi-Fi traffic could read
  the summary and copy the device key. The phone view never accepts changes, and "Disconnect all
  devices" invalidates every key at once.
- The server never listens on a public address on its own, but a router that forwards port 47321
  from the internet would expose the pairing page. Peers with a public address are refused
  regardless.
- The demo mode and `serve --demo` never start the server; their Settings show an example
  address.

## Limits

- The phone must be on the same network as the computer, and the desktop app must be running.
- Some networks (guest Wi-Fi, "client isolation") block devices from reaching each other.
- A computer with several network interfaces shows the address its default route uses.
