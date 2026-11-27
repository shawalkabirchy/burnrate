# Burnrate

**Your Claude plan limits, always on screen.** Burnrate is a tiny always-on-top Windows widget that shows your 5-hour and weekly usage while you code. It tells you *when* you'll run out at your current pace, so you don't have to keep opening the usage page in a browser.

Free and open source. No account, no telemetry.

<p align="center">
  <img src="docs/pill.png" alt="Compact widget: 5-hour window at 47%, limit forecast at 1:54 PM, weekly at 6%" width="307"><br><br>
  <img src="docs/panel.png" alt="Expanded panel: 5-hour and weekly limits with forecasts, and per-project token usage" width="331">
</p>

## Features

- **Live limits**: 5-hour and weekly usage with reset countdowns, refreshed every minute.
- **Burn-rate forecast**: shows *"At this pace you'll hit the limit around 3:40 PM"* or *"On pace for 64% by reset"*, with a striped projection on each bar.
- **Alerts**: Windows notifications at 80% and 95%, when you're on pace to run out within the hour, and when a limit resets.
- **Per-project breakdown**: which repos used the most tokens in this 5-hour window, today, or this week (from Claude Code's local logs).
- **Tray ring**: the tray icon fills up with your 5-hour usage (green → amber → red). Hover it for details.
- **Stays out of the way**: drag it anywhere and it remembers the spot. It expands away from screen edges, hides to the tray, and follows the light/dark theme.

## Requirements

- Windows 10 or 11
- [Claude Code](https://docs.claude.com/en/docs/claude-code) signed in with a Claude.ai **Pro, Max or Team** plan (`claude`, then `/login`)

## Install

Download the latest installer from the [Releases page](https://github.com/shawalkabirchy/burnrate/releases/latest) and run it. It installs for your user only, so it needs no admin rights.

The installer isn't code-signed yet, so Windows SmartScreen may say *"Windows protected your PC"*. Click **More info**, then **Run anyway**.

Right-click the tray icon to turn on **Start with Windows**.

## How it works & privacy

| What | Where it comes from | What leaves your PC |
|---|---|---|
| Plan limits | The sign-in Claude Code already saved in `~/.claude/.credentials.json`. Only `claudeAiOauth.accessToken` is read. | One request a minute to `api.anthropic.com/api/oauth/usage`, with that token. Nothing else. |
| Per-project usage | Claude Code's session logs, `~/.claude/projects/**/*.jsonl`. Only token counts, timestamps and the project folder are kept. Message content is never stored. | Nothing |
| Settings & forecast history | `%APPDATA%\dev.burnrate.widget\state.json` | Nothing |

- Burnrate never writes to Claude Code's files, never logs the token, and makes no other network calls.
- `CLAUDE_CONFIG_DIR` is respected if you've moved Claude Code's config folder.

### Why it sometimes says "sign-in expired"

Burnrate **does not refresh** the access token itself. Refreshing would rotate Claude Code's credentials and could sign you out of Claude Code. Tokens last several hours, and Claude Code refreshes them whenever you use it. If you haven't used Claude Code for a while, the widget keeps showing the last known values (dimmed) until you do.

## How the numbers are calculated

- **5-hour forecast**: a least-squares fit over the last 40 minutes of readings gives your current pace. With less history, it falls back to the average pace since the window opened.
- **Weekly forecast**: your average pace since the week started. This smooths out the day/night rhythm. It waits until the week is a day old, so one busy morning isn't stretched across seven days.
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
npm test        # Rust unit tests: forecast, alerts, log parsing, API parsing
npm run build   # installer -> src-tauri/target/release/bundle/nsis/
```

### Project layout

```
src/                  Widget UI (plain HTML/CSS/JS, no bundler)
src-tauri/src/
  main.rs             Window, commands, startup
  engine.rs           Refresh loop: logs → limits → forecast → alerts → UI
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
- Live session view: context % and running/waiting state for each open Claude Code session
- macOS and Linux builds (Tauri already supports them; macOS keeps the sign-in in Keychain)
- Multiple accounts

## Disclaimer

Burnrate is an unofficial community project. It isn't affiliated with or endorsed by Anthropic. It relies on an undocumented endpoint that may change or stop working at any time. Claude is a trademark of Anthropic.

## License

[MIT](LICENSE)
