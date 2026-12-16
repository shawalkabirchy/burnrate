# Burnrate privacy policy

Last updated: December 16, 2026

Burnrate is a desktop widget that shows your Claude plan limits. It has no account, no telemetry, no analytics and no ads. It doesn't collect, sell or share personal data. Everything it keeps stays on your PC.

## What Burnrate reads

- **Claude Code's sign-in** (`~/.claude/.credentials.json`): only the access token, its expiry and your plan type. The token is never logged, stored elsewhere or sent anywhere except to Anthropic, as described below.
- **Claude Code's profile** (`~/.claude.json`): only the signed-in account's email address, to show in the widget which account the limits belong to. It isn't stored or sent anywhere, and you can hide it with "Show account email" in the tray menu.
- **Claude Code's session logs** (`~/.claude/projects/**/*.jsonl`): only token counts, timestamps, session ids and project folder names, to show usage per project. Message content is never stored or sent anywhere.
- **Claude Code's statusline**, only if you turn on the live feed: plan limits, context usage, the model name and the project folder.

## What Burnrate stores

Settings and usage history, in `%APPDATA%\dev.burnrate.widget` on your PC. Uninstalling Burnrate doesn't delete this folder; you can delete it yourself.

If you turn on the live feed, Burnrate changes the `statusLine` entry of Claude Code's `~/.claude/settings.json` (after backing the file up), and puts it back when you turn the feed off.

## What leaves your PC

- A request to Anthropic's usage endpoint (`api.anthropic.com`), with your Claude Code access token, to read your plan limits: about every 5 to 10 minutes while Burnrate runs. Anthropic's own privacy policy covers that request.
- The version installed from GitHub (not the Microsoft Store version) checks this project's GitHub Releases for updates once a day. You can turn that off in the tray menu. The Microsoft Store version is updated by the Store.

Nothing else is sent anywhere.

## Contact

Questions: open an issue at https://github.com/shawalkabirchy/burnrate/issues

Burnrate is an unofficial community project. It isn't affiliated with or endorsed by Anthropic.
