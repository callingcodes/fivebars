# Fivebars

Fivebars puts your internet connection in the Mac menu bar and the Linux bar: five signal bars and
your latest ping time, updated every second by default. All five bars means fast and steady; fewer
means slow or lost pings. Native Swift app for Apple silicon Macs (macOS 14 or later), plus a Rust
daemon (`fivebarsd`), Omarchy 4 plugin, and Waybar module for Linux. No account, no tracking: it
pings one host you choose (and on macOS checks for updates once a day).

<p align="center"><img src="site/assets/popover.webp" width="420" alt="The Fivebars menu under the menu bar item: quality word, host, a five-minute latency chart and statistics"></p>

- **Download (macOS)**: <https://callingcodes.com/fivebars/download/latest> (notarized DMG; the app
  then updates itself through Sparkle)
- **Linux (Omarchy 4 and Waybar)**: see [linux/README.md](linux/README.md)
- Website: <https://callingcodes.com/fivebars> (support: <https://callingcodes.com/fivebars/support>,
  privacy: <https://callingcodes.com/fivebars/privacy>)
- Bundle identifier: `com.callingcodes.fivebars`
- Developer: Calling Codes

## Features

- Menu bar item with five signal bars and the latest ping time: `23ms` under 100 ms, then
  seconds with one decimal (`0.1s` to `9.9s`), so the ping is always four characters wide.
  Optionally `23ms (4%)` with recent packet loss. A warning triangle and `Failed` when the
  connection is down. The item keeps one fixed width for the current display settings, so
  the icons next to it never shift.
- Tooltip: latest ping time and recent packet loss.
- Click the item (left or right click) to open its menu, on the system menu material: quality word
  (Excellent / Good / Fair / Poor / Very poor), host and resolved address, a live 5-minute latency
  chart (one bar per few seconds, orange when slow, red when a ping was lost or very slow), and
  Session vs All Time statistics (pings sent, replies lost, packet loss, average / fastest /
  slowest). Below them: Change Host… (when the connection is down), Reset Session Stats (hold
  Option for Reset All Time Stats…), Check for Updates…, Settings… (⌘,), About Fivebars and
  Quit Fivebars (⌘Q).
- Software updates through Sparkle 2: a daily check, and you are asked before anything is
  installed (automatic installs can be turned on in Settings).
- Optional "Connection down" / "Connection restored" notifications.
- Launch at login.
- Unprivileged ICMP (no root, no helper): IPv4 and IPv6.
- Recovers on its own after sleep/wake, network changes (Wi-Fi switch, VPN, cable) and DNS
  failures.

## How quality is measured

- One ICMP echo per second (by default; see Ping Every in Settings) to the configured host. Pings from the
  last 30 s form the window; at slower intervals the window is max(30 s, 10 pings x interval), so it
  always holds at least 10 pings, and the 1.2x recency weighting stays per ping. Failed comes after
  timeout + max(2, min(4, 60 s worth of)) missed pings: 8 s at 1 s, 24 s at 5 s, 124 s at 60 s.
- Each ping gets a score:
  - round-trip time at or below the **slow ping threshold** (default 100 ms): 1;
  - between the threshold and threshold + 900 ms: falls linearly from 1 to 0, and keeps
    falling (down to -2.5) past that;
  - no reply after the ping timeout (4 s): lost, -2.5;
  - an unanswered ping still younger than threshold + 900 ms is not scored yet.
- The window score is a weighted mean in which each newer ping weighs 1.2x the one before it.
- Bars = `min(floor(clamp(score, 0, 1) * 5), 4) + 1`, so 1 to 5 bars.
- Packet loss = lost pings / pings in the window.
- A running connection is declared down when no reply arrived for timeout + 4 s (8 s by
  default); the pinger is then restarted (re-resolving the host) until replies come back, at
  least every 15 s.
- At launch, after wake, after a network change or a host change, a failed start (DNS not ready,
  no socket) is retried quietly for a 10 s grace period first. So an unresolvable host shows
  `Failed` after about 14 s, not 8 s. A lookup still running after 10 s is abandoned and retried.

## Build from source

### macOS

Requires Xcode 16 or later (Swift 6 toolchain) on an Apple silicon Mac.

```sh
scripts/build-app.sh            # builds build/Fivebars.app (release, arm64, ad-hoc signed)
scripts/build-app.sh --install  # also quits a running copy and installs to /Applications
make test-mac                   # runs the FivebarsCore unit tests and shared spec vectors
```

`(cd macos && swift run Fivebars)` works for quick iteration, but notifications, launch at login
and updates need the bundled app.

### Linux and Omarchy

Requires the `fivebarsd` daemon on your `PATH` (optional: `libnotify` for connection alerts,
`glib2` for `gdbus` sleep/wake detection). See [linux/README.md](linux/README.md) for Waybar
configuration and the Arch `PKGBUILD`.

Install a prebuilt static binary from GitHub Releases (replace `x86_64` with `aarch64` on ARM):

```sh
mkdir -p ~/.local/bin
curl -fsSLO https://github.com/callingcodes/fivebars/releases/latest/download/fivebarsd-linux-x86_64.tar.gz
curl -fsSLO https://github.com/callingcodes/fivebars/releases/latest/download/SHA256SUMS.txt
sha256sum -c --ignore-missing SHA256SUMS.txt
tar -xzf fivebarsd-linux-x86_64.tar.gz -C ~/.local/bin fivebarsd
```

Or build from source with Rust 1.88 or later:

```sh
make build-linux
install -Dm755 linux/fivebarsd/target/release/fivebarsd ~/.local/bin/fivebarsd
```

Install and enable the Omarchy 4 bar widget:

```sh
omarchy plugin add https://github.com/callingcodes/fivebars.git --enable
```

Click the widget to open the 5-minute latency chart and stats panel. Change settings with
**Settings…** in the panel, or with
`omarchy bar set com.callingcodes.fivebars hostname example.com`.

To remove the plugin and daemon:

```sh
omarchy plugin disable com.callingcodes.fivebars
omarchy plugin remove com.callingcodes.fivebars
rm -f ~/.local/bin/fivebarsd
```

Run `make test-linux` for unit tests, shared spec vectors, and clippy, and `make smoke-linux` for
the live loopback smoke suite.

The version lives in one place, the `VERSION` file (`major.minor.patch`). `build-app.sh` writes it
to `CFBundleShortVersionString` and derives `CFBundleVersion` from it (major × 10000 + minor × 100 +
patch, so 2.0.1 is build 20001), which keeps Sparkle's build numbers growing with no second number
to maintain. `VERSION=0.9.0 scripts/build-app.sh` builds another version without editing the file.

## First run

- Fivebars has no Dock icon; look for the bars in the menu bar.
- **Notifications**: permission is requested when you turn on Connection Up/Down Alerts in
  Settings. If you declined, re-enable it in System Settings > Notifications > Fivebars.
- **Launch at login**: uses `SMAppService`. If macOS asks for approval, Fivebars opens
  System Settings > General > Login Items; enable Fivebars there. Install to /Applications first
  so the registered login item points at a stable location.
- **Other Macs**: a build from `scripts/build-app.sh` is ad-hoc signed, not notarized (releases
  from `scripts/release.sh` are notarized and open normally). A copy downloaded or transferred to
  another Mac is quarantined: Control-click the app and choose Open, or on newer macOS use
  System Settings > Privacy & Security > Open Anyway. Alternatively:
  `xattr -dr com.apple.quarantine /Applications/Fivebars.app`.

## Settings

Settings window: host to ping (applied on Return or when the field loses focus), ping every
(1 to 60 s in whole seconds, field plus stepper, default 1 s, applied at once; slower means less traffic and battery), slow ping
threshold (50 to 2000 ms, step 10), display (Icon and Text / Icon Only / Text Only), packet loss
text, connection alerts, launch at login, check for updates automatically, install updates
automatically, Last Checked with Check Now, Restore Default Settings.

Stored in the `com.callingcodes.fivebars` user defaults domain:

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `Hostname` | string | `1.1.1.1` | Host to ping (name or address) |
| `SlowPingLowThreshold` | number (ms) | `100` | Slow ping threshold |
| `PingTimeout` | number (s) | `4` | Ping timeout; no UI, set with `defaults` |
| `ShowIcon` | bool | `true` | Show bars |
| `ShowText` | bool | `true` | Show ping time |
| `ShowPacketLossText` | bool | `false` | Append `(n%)` to the title |
| `ShowNotifications` | bool | `false` | Connection up/down alerts |

Example: `defaults write com.callingcodes.fivebars PingTimeout -float 2` (then restart Fivebars).

Sparkle keeps its own keys in the same domain (`SUEnableAutomaticChecks`, `SUAutomaticallyUpdate`,
`SULastCheckTime`, ...). The defaults it starts from are in `macos/Resources/Info.plist`: the feed
`https://callingcodes.com/fivebars/appcast.xml`, the public EdDSA key, daily checks
(`SUScheduledCheckInterval` 86400), no automatic install, no system profile. Update checks send the
User-Agent `Fivebars/<version> Sparkle/<version> macOS/<major.minor>`, which callingcodes.com counts
anonymously. To test against another feed:
`defaults write com.callingcodes.fivebars SUFeedURL http://127.0.0.1:8765/appcast.xml` (and
`defaults delete com.callingcodes.fivebars SUFeedURL` afterwards).

Launch at login is not a defaults key; it is the `SMAppService` registration state. Restore
Default Settings does not change it.

## Statistics storage

All-time statistics are kept per host in
`~/Library/Application Support/Fivebars/stats.json` (sent, replied, lost, average, fastest,
slowest), saved every 20 s, on host change and at quit. Session statistics live in memory only.
Pings sent and lost are not counted while the connection is down.

## Releasing

Releases are notarized, signed for Sparkle and served from callingcodes.com by
`scripts/release.sh`. The process, the dry runs and the one-time setup are in
[docs/RELEASING.md](docs/RELEASING.md).

## Design choices

- Average ping time is a true running mean.
- No "Connection down" notification at launch, and no false alarm after waking from sleep.
- An empty scoring window (no ping old enough to score) does not flag the connection as
  failed; only the watchdog or a pinger error (DNS, socket) does.
- Default host is `1.1.1.1`.
- Restarts pinging on network path changes and after wake, instead of waiting for the watchdog.
- Bars are drawn as template images, so they match light/dark menu bars and any scale.
- Launch at login uses `SMAppService` and works from any location.
- Shows DNS / socket errors in the menu and settings.

## Project layout

```
VERSION                           the version (single source)
Makefile                          test, build, smoke, and lint entry points
manifest.json                     Omarchy 4 plugin manifest (points into linux/omarchy-plugin/)
preview.png                       Omarchy plugin marketplace preview
.github/workflows/                Linux CI and GitHub Releases workflows
spec/                             shared contract between macOS and Linux
  protocol.schema.json            NDJSON Snapshot/Command schema (Draft 2020-12)
  vectors.json                    135 golden test vectors run by both Swift and Rust tests
macos/                            macOS app (Swift 6, macOS 14+)
  Package.swift                   SwiftPM manifest
  Sources/FivebarsCore/           UI-free logic (scoring, stats, ledger, watchdog, ICMP, selector)
  Sources/Fivebars/               menu bar app, Sparkle updater, settings, popover chart
  Tests/FivebarsCoreTests/        Swift Testing unit tests and shared spec vector tests
  Resources/Info.plist            bundle metadata (LSUIElement)
linux/                            Linux daemon, UIs, and packaging
  fivebarsd/                      Rust ICMP/Netlink/logind daemon (NDJSON + Waybar output)
  omarchy-plugin/                 Omarchy 4 Quickshell bar widget and popup panel
  waybar/                         Waybar custom module config and stylesheet
  aur/PKGBUILD                    Arch Linux package build for fivebarsd
  README.md                       Linux, Omarchy, and Waybar setup guide
scripts/build-app.sh              build macOS app, embed Sparkle, sign, install
scripts/release.sh                release: notarize, zip, DMG, appcast, R2 upload
docs/RELEASING.md                 the release process and one-time setup
release-notes/<version>.html      written per release, embedded in the appcast
site/                             landing, privacy and support pages
```

## Known limitations

- **Very slow DNS**: if your resolver always takes more than 10 s to answer and never caches the
  answer, Fivebars keeps abandoning the lookup and shows `Failed`. With normal resolvers the
  retry is answered from cache at once.
- **Hosts with several addresses**: if one address answers, but slower than the ping timeout
  (4 s), Fivebars may keep using it and show a very poor connection instead of trying a healthy
  address of the same host.
- **Network change during a slow lookup**: on a very slow link (replies of 2 s or more), a network
  change while the host is still being looked up can show a brief false `Failed` (about 5 s)
  before it recovers.

## License

MIT, see [LICENSE](LICENSE).
