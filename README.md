# Auto Spotify

A desktop app that watches **how fast you're working** (mouse movement, clicks, typing and window switching) and switches your Spotify music to match:

- **Focus**: calmer music when you're working steadily.
- **Power mode**: faster music when you're working hard.

Short bursts, like quickly typing a prompt, don't change the mode. Your pace is a rolling 60-second average, and a new mode has to last 100 seconds before the music switches. The app only **counts** events. It never records what you type.

You can also set:
- **App pairs**: when certain apps are open, play Focus, Power or a chosen playlist.
- **Desktop rules**: give each virtual desktop its own music (Linux; experimental on macOS).

## Requirements

- **Spotify Premium.** Spotify only lets apps start playback for Premium accounts.
- **Your own Spotify Client ID.** It's free and takes about 2 minutes (see below). Spotify limits each Client ID to 5 users, so the app can't ship with a shared one.
- Spotify open on some device (desktop app, phone or web player), so there's somewhere to play.

## 1. Install

Download the file for your system from the [latest release](https://github.com/sathyagitty/auto_spotify/releases/latest).

### macOS (Apple Silicon)
1. Open `auto-spotify_<version>_aarch64.dmg` and drag **auto-spotify** into **Applications**.
2. The app isn't signed by Apple, so macOS blocks the first launch. To allow it, use either option:
   - Open it once, then go to **System Settings → Privacy & Security** and click **Open Anyway**, or
   - Run `xattr -dr com.apple.quarantine /Applications/auto-spotify.app` in Terminal.
3. Grant **Accessibility** access (needed to count mouse and keyboard activity): **System Settings → Privacy & Security → Accessibility**, turn on **auto-spotify**, then quit and reopen the app.

### Windows
1. Run `auto-spotify_<version>_x64-setup.exe` (or the `.msi`).
2. If SmartScreen warns about an unknown publisher, click **More info → Run anyway**.

### Linux
- **Debian/Ubuntu:** `sudo apt install ./auto-spotify_<version>_amd64.deb`
- **Fedora/openSUSE:** `sudo dnf install ./auto-spotify-<version>-1.x86_64.rpm`
- **Any distro:** `chmod +x auto-spotify_<version>_amd64.AppImage && ./auto-spotify_<version>_amd64.AppImage`

**Wayland only:** the app reads input counts from `/dev/input`, so your user must be in the `input` group:
```sh
sudo usermod -aG input $USER
```
Then log out and back in (or reboot). Touchpads aren't supported yet on Wayland. On X11 this step isn't needed.

## 2. Create your Spotify Client ID

1. Go to the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) and log in.
2. Click **Create app**. Use any name and description.
3. Under **Redirect URIs**, add exactly: `http://127.0.0.1/callback`
4. Under **Which API/SDKs are you planning to use?**, tick **Web API**. Save.
5. Open the app's **Settings** and copy the **Client ID**. You don't need the secret.
6. If someone else will use your Client ID, add their Spotify email under **User Management** (up to 5 people).

## 3. Connect

1. Open Auto Spotify and click the **gear** (Settings).
2. Paste your Client ID into the **Client ID** field and save.
3. Click **Log in**. Your browser opens. Approve access and return to the app.
4. Start playing something in Spotify once, so the app has an active device to control.

## 4. Use it

- **Home** shows your current mode, your pace score, and how long until the next switch. **Reset pace** clears the score and drops straight back to Focus.
- **Settings → Playlists**: by default the app searches Spotify for a fitting playlist per mode (you can edit the search words). Use **or pick a playlist ›** to use one of your own. Your own playlists work best, because Spotify blocks apps from playing many of its editorial playlists.
- **Settings → Pace**: **Sensitivity** sets how easily you reach Power mode. **Switch sensitivity** sets how much fast window switching (Cmd/Alt+Tab) counts. Start low (1) and raise it if it never switches.
- **Pairs**: add a pair of apps → music. While those apps are running, the pair decides.
- **Windows**: give each desktop a mode or playlist.
- **Who decides:** desktop rule › app pair › pace. Each layer can be turned off.
- **Settings → Window → Keep on top of all desktops** keeps the window visible on every desktop (handy for screen recording).
- The menu bar / tray icon shows your live score against the Power threshold (for example `24/30`), and a notification appears on each switch.

## Build from source

Needs [Rust](https://rustup.rs) and Node.js. On Linux, also install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
cd src-tauri
cargo run            # run in dev mode
cargo test           # run the tests
```

To make an installer: `npm run tauri build`. You can bake a Client ID into a build with the `SPOTIFY_CLIENT_ID` environment variable. Otherwise users enter their own in Settings.

## Troubleshooting

| Problem | Fix |
|---|---|
| Pace stays at 0 on macOS | Grant Accessibility (Install step 3), then restart the app. |
| Pace stays at 0 on Linux Wayland | Join the `input` group, then log out and back in. |
| "Log in" fails / redirect error | The redirect URI in the Spotify dashboard must be exactly `http://127.0.0.1/callback`. |
| Music doesn't start | Open Spotify on a device first. A Premium account is required. |
| Switches too often | Lower **Sensitivity** in Settings. |
