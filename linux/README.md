# Fivebars for Linux

`fivebarsd` pings one host and writes the connection quality to stdout. The Omarchy plugin and the
Waybar module both show what it writes. Scoring and wording match the macOS app because both sides
pass the vectors in [`spec/`](../spec).

| Folder | Contents |
|--------|----------|
| [`fivebarsd/`](fivebarsd) | The daemon, in Rust |
| [`omarchy-plugin/`](omarchy-plugin) | Bar widget and panel for Omarchy 4 |
| [`waybar/`](waybar) | Module and style for Waybar |
| [`aur/`](aur) | `PKGBUILD` for the `fivebarsd` package |

## Install fivebarsd

### From GitHub Releases (no Rust toolchain required)

Download the static binary for your architecture (`x86_64` or `aarch64`), verify its checksum, and
extract it into `~/.local/bin` (already on `omarchy-shell`'s `PATH`):

```sh
mkdir -p ~/.local/bin
curl -fsSLO https://github.com/callingcodes/fivebars/releases/latest/download/fivebarsd-linux-x86_64.tar.gz
curl -fsSLO https://github.com/callingcodes/fivebars/releases/latest/download/SHA256SUMS.txt
sha256sum -c --ignore-missing SHA256SUMS.txt
tar -xzf fivebarsd-linux-x86_64.tar.gz -C ~/.local/bin fivebarsd
```

### From source

From a checkout, with Rust 1.88 or later:

```sh
make build-linux
install -Dm755 linux/fivebarsd/target/release/fivebarsd ~/.local/bin/fivebarsd
```

### Arch Linux `PKGBUILD`

From the first tagged release that contains `linux/` (1.1.0 does not):

```sh
cd linux/aur
updpkgsums
makepkg -si
```

Check that it can ping. It prints one JSON object per line until you press Ctrl+C:

```sh
fivebarsd --no-stats
```

If the `down_reason` is `socket_error`, your group may not open unprivileged ping sockets. This
command shows the range of groups that may:

```sh
sysctl net.ipv4.ping_group_range
```

All-time statistics are in `$XDG_STATE_HOME/fivebars/stats.json`, by default under
`~/.local/state`. Notifications need `notify-send` from `libnotify`.

## Add the Omarchy plugin

The repository root holds [`manifest.json`](../manifest.json) pointing to
`linux/omarchy-plugin/BarWidget.qml`, so Omarchy installs directly from this repository without a
mirror:

```sh
omarchy plugin add https://github.com/callingcodes/fivebars.git --enable
```

To try it from a local checkout:

```sh
omarchy plugin validate .
omarchy plugin add "file://$PWD" --enable
```

After `omarchy plugin update`, run `omarchy restart shell`. QML can keep the old
`FivebarsService.qml` in use until the shell restarts.

Omarchy refuses symlinks inside a plugin repository (`omarchy plugin validate`); `make lint` checks
that no tracked symlink is added to this repository and that `manifest.json` matches [`VERSION`](../VERSION).

Click the widget to open the panel. **Settings…** opens a window for every setting below except
`daemonPath`, and **About Fivebars** shows the version. While the connection is down, **Change
Host…** opens the settings at the host. Changes apply at once and are saved in
`~/.config/omarchy/shell.json`. **Restore Default Settings** keeps your `daemonPath`.

Both windows need Omarchy 4.5 or later. The widget and the panel also work on 4.0. On any version,
you can change a setting from a terminal:

```sh
omarchy bar set com.callingcodes.fivebars hostname example.com
```

| Key | Default | Values |
|-----|---------|--------|
| `hostname` | `1.1.1.1` | Name or address |
| `pingIntervalSecs` | `1` | 1 to 60 |
| `slowPingThresholdMs` | `100` | 50 to 2000 |
| `display` | `iconAndText` | `iconAndText`, `iconOnly`, `textOnly` |
| `lossMode` | `whenLossy` | `off`, `whenLossy`, `always` |
| `notifications` | `false` | `true`, `false` |
| `daemonPath` | `fivebarsd` | A command on the shell's `PATH`, or an absolute path |

The widget shows a warning triangle and `Failed` when it cannot run `fivebarsd`. The panel says why.
The plugin tries again after 1 s, then doubles the wait up to 30 s.

To remove the plugin:

```sh
omarchy plugin disable com.callingcodes.fivebars
omarchy plugin remove com.callingcodes.fivebars
```

## Set up Waybar

1. Copy the two files:

   ```sh
   cp linux/waybar/config.jsonc ~/.config/waybar/fivebars.jsonc
   cp linux/waybar/style.css ~/.config/waybar/fivebars.css
   ```

2. In `~/.config/waybar/config.jsonc`, add `"include": ["~/.config/waybar/fivebars.jsonc"]`, and add
   `"custom/fivebars"` to `modules-right`.
3. At the top of `~/.config/waybar/style.css`, add `@import "fivebars.css";`.
4. Restart Waybar.

The icons need a Nerd Font. To ping another host, add `--host <host>` to `exec`. `fivebarsd --help`
lists every option.

## Test

```sh
make test-linux    # unit tests, shared vectors and clippy, needs node
make smoke-linux   # runs the daemon against the loopback, needs uv
```

## Still to verify manually

Core daemon execution, `omarchy plugin validate`, `omarchy agent look plugin`, single-repo
`omarchy plugin add` / `enable` / `update` / `disable` / `remove`, and `makepkg` against a local
tarball have been verified on Arch / Omarchy 4.6.3. These scenarios still need interactive or
release-time checks:

- The panel's position and its closing on an outside click, on a horizontal and a vertical bar.
- Two monitors: `pgrep -c fivebarsd` prints 1.
- Recovery after suspend, and after a change of network.
- The Waybar module's icons and width with your font.
- `updpkgsums && makepkg -si` against the published release tarball once a tag contains `linux/`.
