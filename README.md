# Burnrate

**Your Claude plan limits, always on screen.** Burnrate is a tiny always-on-top Windows widget that shows your 5-hour and weekly usage while you code. It tells you *when* you'll run out at your current pace, so you don't have to keep opening the usage page in a browser.

Free and open source. No account, no telemetry.

<p align="center">
  <img src="docs/pill.png" alt="Compact widget: 5-hour window at 47%, limit forecast at 1:54 PM, weekly at 6%" width="307"><br><br>
  <img src="docs/panel.png" alt="Expanded panel: 5-hour and weekly limits with forecasts, and per-project token usage" width="331">
</p>

## Features

- **Live limits**: 5-hour and weekly usage with reset countdowns, refreshed every few minutes (instantly with the live feed).
- **Live feed** (optional): turn it on from the tray and your limits update the moment Claude Code replies, straight from Claude Code itself. You also see how full each open session's context window is. Burnrate then only asks Anthropic's usage endpoint every few minutes, as a fallback.
- **Burn-rate forecast**: shows *"At this pace you'll hit the limit around 3:40 PM"* or *"On pace for 64% by reset"*, with a striped projection on each bar.
- **Pace coaching**: when you're on track to run out, it tells you how far to slow down (*"Slow to 9%/h to make it to the reset"*). A tick on each bar marks where even pace would be right now.
- **Reopen at reset**: hit the limit mid-task? Queue the project, and when the limit resets Burnrate opens a terminal with that Claude Code session ready to continue. It never sends anything on its own.
- **Plan fit**: after a week of use, it tells you whether your plan fits how you work, for example *"Hit the 5-hour limit 4 times in 14 days: Max 5x would give you room"*, or that a smaller plan would do.
- **Alerts**: Windows notifications at 80% and 95%, when you're on pace to run out within the hour, and when a limit resets.
- **Per-project breakdown**: which repos used the most tokens in this 5-hour window, today, or this week (from Claude Code's local logs).
- **Tray ring**: the tray icon fills up with your 5-hour usage (green → amber → red). Hover it for details.
- **Stays out of the way**: drag it anywhere and it remembers the spot. It expands away from screen edges, hides to the tray, and follows the light/dark theme.

## Requirements

- Windows 10 or 11
- [Claude Code](https://docs.claude.com/en/docs/claude-code) signed in with a Claude.ai **Pro, Max or Team** plan (`claude`, then `/login`)

## Install

Download the latest installer from the [Releases page](https://github.com/shawalkabirchy/burnrate/releases/latest) and run it. It installs for your user only, so it needs no admin rights.

The installer isn't code-signed yet, so Windows SmartScreen may say *"Windows protected your PC"*. Click **More info**, then **Run anyway**. See the [code signing policy](#code-signing-policy).

Right-click the tray icon to turn on **Start with Windows** and the **Live feed from Claude Code**.

Burnrate updates itself: it checks GitHub once a day and offers *Update and restart* in the tray menu. (Version 0.1.0 had no updater, so install 0.2.0 once by hand.)

## How it works & privacy

| What | Where it comes from | What leaves your PC |
|---|---|---|
| Plan limits | The sign-in Claude Code already saved in `~/.claude/.credentials.json`. Only the access token, its expiry and your plan type are read. | A request to `api.anthropic.com/api/oauth/usage` with that token: every 5 minutes, or every 10 minutes as a fallback with the live feed on. If Anthropic rate-limits it, Burnrate backs off for up to 20 minutes. Nothing else. |
| Live feed (off until you turn it on) | Claude Code's statusline: after each reply, Claude Code passes session info to Burnrate's small relay program (`burnrate-statusline.exe`). Only plan limits, context %, the model name and the project folder are kept, in `%APPDATA%\dev.burnrate.widget\live\`. | Nothing |
| Per-project usage | Claude Code's session logs, `~/.claude/projects/**/*.jsonl`. Only token counts, timestamps, session ids and the project folder are kept. Message content is never stored. | Nothing |
| Settings, forecast & plan-fit history | `%APPDATA%\dev.burnrate.widget\state.json` | Nothing |
| Updates | Tauri's updater. Installers are signed, and Burnrate only installs updates signed with its own key. | Once a day, a download of `latest.json` from this repo's GitHub Releases. Turn it off with *Check for updates daily* in the tray. |

- Burnrate never logs the token and makes no other network calls.
- It writes to Claude Code's files only when you turn on the live feed, and then only the `statusLine` entry of `~/.claude/settings.json`. It backs the file up first (`settings.json.burnrate-backup`). If you already had a statusline, it keeps showing: Burnrate's relay runs it for you. Turning the live feed off, or uninstalling Burnrate, puts your statusline back. If you change the statusline yourself, Burnrate turns the live feed off instead of overwriting your change.
- *Reopen at reset* runs `claude --resume <session>` (or `claude --continue`) in the project folder, in a new terminal. It doesn't type or send anything.
- `CLAUDE_CONFIG_DIR` is respected if you've moved Claude Code's config folder.

### Why it sometimes says "sign-in expired"

Burnrate **does not refresh** the access token itself. Refreshing would rotate Claude Code's credentials and could sign you out of Claude Code. Tokens last several hours, and Claude Code refreshes them whenever you use it. If you haven't used Claude Code for a while, the widget keeps showing the last known values (dimmed) until you do.

## How the numbers are calculated

- **5-hour forecast**: a least-squares fit over the last 40 minutes of readings gives your current pace. With less history, it falls back to the average pace since the window opened.
- **Weekly forecast**: your average pace since the week started. This smooths out the day/night rhythm. It waits until the week is a day old, so one busy morning isn't stretched across seven days.
- **Pace coaching**: *"Slow to X%/h"* is what's left (100% minus current) divided by the hours until the reset. The even-pace tick sits at the share of the window that has passed.
- **Plan fit** looks at the last 14 days of windows Burnrate saw (at least 7 days and 5 windows). It suggests a bigger plan if you hit the 5-hour limit 3 or more times or used 90% or more of a week. It suggests a smaller one if even your busiest window would fit in under about 80% of it. It assumes Max 5x and Max 20x give 5x and 20x Pro's limits, so treat it as an estimate.
- **Project tokens** = input + output + cache writes. Cache reads are excluded because they're huge in Claude Code but cheap; hover a row to see them. Projects only cover Claude Code; claude.ai chats still count toward your plan limits but have no local logs.

## Build from source

You'll need:

- [Rust](https://rustup.rs)
- Visual Studio Build Tools with **Desktop development with C++**
- Node.js 18+

Then run:

```sh
npm install
npm run dev     # run the widget (UI changes reload live)
npm test        # Rust unit tests: forecast, alerts, plan fit, log and API parsing, live feed, settings edits
npm run build   # installer -> src-tauri/target/release/bundle/nsis/
```

### Releasing

Releases are built by GitHub Actions (`.github/workflows/release.yml`) and signed for the updater.

1. Once: create the updater signing key with `npx tauri signer generate -w ~/.tauri/burnrate.key`. Put the public key in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). Add the private key and its password as the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Keep the key safe: without it, installed copies can't be updated.
2. Bump the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, then push a matching tag (`git tag v0.2.0 && git push origin v0.2.0`).
3. The workflow tests, builds and creates a **draft** release with the installer, its `.sig` and `latest.json`. Write the notes and publish it. Installed copies pick it up within a day.
4. The same run builds the Microsoft Store package (`.msix`) as a workflow artifact. Upload it in Partner Center: see [docs/microsoft-store.md](docs/microsoft-store.md).

### Project layout

```
src/                  Widget UI (plain HTML/CSS/JS, no bundler)
msix/                 Microsoft Store package manifest and identity (docs/microsoft-store.md)
statusline/           The live-feed relay (burnrate-statusline.exe) and settings.json editing
src-tauri/src/
  main.rs             Window, commands, startup
  engine.rs           Refresh loop: logs → live feed / limits → forecast → alerts → UI
  feed.rs             Turning the live feed on and off, keeping it connected
  live.rs             Live-feed records → limits and sessions
  plan_fit.rs         Window history and plan advice
  resume.rs           Reopening a session at reset
  startup.rs          Start with Windows (Run key, or the Store package's startup task)
  updates.rs          Self-update from GitHub Releases
  usage.rs            Usage endpoint client (lenient parsing)
  credentials.rs      Reads Claude Code's sign-in (read-only)
  forecast.rs         Burn-rate forecast
  alerts.rs           Notifications, once per window
  projects.rs         Incremental per-project log scanner
  tray.rs             Tray menu and the live ring icon
  store.rs            Settings and state file
```

## Roadmap

Good first issues:

- WSL support (read the sign-in from the WSL home folder)
- Configurable alert thresholds and refresh interval
- Running/waiting state for each open Claude Code session (via Claude Code hooks)
- macOS and Linux builds (Tauri already supports them; macOS keeps the sign-in in Keychain)
- Multiple accounts

## Code signing policy

Burnrate has applied for free code signing from SignPath Foundation. Until that is approved, releases are not code-signed (Windows shows them as from an unknown publisher). Once it is:

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

**What gets signed:** only Burnrate's own files (`burnrate.exe`, `burnrate-statusline.exe` and the installer), built by GitHub Actions ([`release.yml`](.github/workflows/release.yml)) from the tagged source in this repository. Nothing built on a personal computer is signed, and no third-party binaries are signed.

**Team roles:**

- Committers and reviewers: [@shawalkabirchy](https://github.com/shawalkabirchy)
- Approvers: [@shawalkabirchy](https://github.com/shawalkabirchy)

Every signing request is approved by hand for each release. Changes from outside contributors are reviewed before they are merged.

**Privacy:** Burnrate talks to two places only: Anthropic's usage endpoint, to read your plan limits, and this repository's GitHub Releases, to check for updates (which you can turn off). It sends no telemetry and has no account. Details are in [How it works & privacy](#how-it-works--privacy).

## Disclaimer

Burnrate is an unofficial community project. It isn't affiliated with or endorsed by Anthropic. It relies on an undocumented endpoint that may change or stop working at any time. Claude is a trademark of Anthropic.

## License

[MIT](LICENSE)
