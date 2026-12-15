# Publishing Burnrate in the Microsoft Store

The Store version is an MSIX package of the same app, built with the `store` feature:

- **No self-updater.** The Store updates it. (Store policy forbids apps updating themselves.)
- **Start with Windows** uses the package's startup task instead of the `Run` registry key (`src-tauri/src/startup.rs`).
- **The live feed's relay** is started through an app execution alias, `%LOCALAPPDATA%\Microsoft\WindowsApps\burnrate-statusline.exe`, because Claude Code can't run a program from inside the package's install folder (`src-tauri/src/feed.rs`).
- **No write virtualization**, so it reads and writes the same files as the installer version: Claude Code's `~/.claude`, and `%APPDATA%\dev.burnrate.widget`.

The Store signs the package. That fixes SmartScreen for Store installs, and you don't need a code signing certificate.

Files: `msix/AppxManifest.xml` (the package manifest template), `msix/identity.json` (the Store identity), `scripts/build-msix.mjs` (the build), `src-tauri/tauri.store.conf.json` (drops the updater settings).

## Building

```sh
npm run msix                         # builds the Store build of the app, then target/msix/Burnrate_<version>_x64.msix
node scripts/build-msix.mjs --no-build   # repackages the last build
```

The release workflow also builds it on every version tag and attaches it to the workflow run as the artifact `burnrate-v<version>-msix`, not to the public release.

## One-time setup in Partner Center

1. **Developer account.** Sign up at https://storedeveloper.microsoft.com as an **individual** developer. It's free. Identity verification can take a day or two.
2. **Reserve the name.** In Partner Center (https://partner.microsoft.com/dashboard): *Apps and games* > *New product* > *MSIX or PWA app*. Burnrate is reserved as **Burnrate Widget** ("Burnrate" was taken). The display names in `msix/AppxManifest.xml` must match the reserved name.
3. **Copy the identity.** Open the app > *Product management* > *Product identity*, and copy three values into `msix/identity.json`:
   - `Package/Identity/Name` → `identityName`
   - `Package/Identity/Publisher` (starts with `CN=`) → `publisher`
   - `Package/Properties/PublisherDisplayName` → `publisherDisplayName`

   Commit the file. These values aren't secret: they're in every copy of the package.
4. Build with `npm run msix`, or push a version tag and download the artifact from the workflow run. The file name no longer ends in `_test`.

## The submission

Start a submission from the app's overview in Partner Center.

### Pricing and availability

- Markets: all. Pricing: **Free**.
- Visibility: public.

### Properties

- Category: **Developer tools**. Subcategory: none.
- Privacy policy URL: https://github.com/shawalkabirchy/burnrate/blob/main/PRIVACY.md
- Website: https://github.com/shawalkabirchy/burnrate
- Support contact: https://github.com/shawalkabirchy/burnrate/issues
- Product declarations: tick none, except *"This product has been tested to meet accessibility guidelines"* only if you have tested it that way.
- System requirements: leave as they are (keyboard and mouse recommended).

### Age ratings

Fill in the IARC questionnaire: category *Utility, productivity, communication, or other*, and answer **No** to everything (no user interaction or sharing, no location, no purchases, no violence or other mature content). Expect a 3+ / Everyone rating.

### Packages

Upload `target/msix/Burnrate_<version>_x64.msix`. Leave device families at **Windows 10/11 Desktop**.

### Store listing (English)

**Description**

```
Your Claude plan limits, always on screen.

Burnrate is a tiny always-on-top widget that shows your Claude 5-hour and weekly usage while you work with Claude Code. It tells you when you'll run out at your current pace, so you don't have to keep opening the usage page in a browser.

• Live limits: 5-hour and weekly usage with reset countdowns.
• Live feed (optional): limits update the moment Claude Code replies, and you see how full each session's context window is.
• Burn-rate forecast: "At this pace you'll hit the limit around 3:40 PM", with a projection on each bar.
• Pace coaching: how far to slow down to make it to the reset.
• Reopen at reset: queue a project and Burnrate reopens that Claude Code session when the limit resets.
• Plan fit: after a week, whether your plan fits how you work.
• Alerts at 80% and 95%, when you're on pace to run out, and when a limit resets.
• Per-project breakdown of token usage, from Claude Code's local logs.
• A tray icon that fills up with your 5-hour usage.

Requires Claude Code signed in with a Claude Pro, Max or Team plan. Burnrate reads the sign-in Claude Code already saved; it has no account of its own and sends no telemetry. Free and open source (MIT).

Burnrate is an unofficial community project. It isn't affiliated with or endorsed by Anthropic. Claude is a trademark of Anthropic.
```

**Short description** (shown on some surfaces): `Claude plan limits on your desktop, with a burn-rate forecast.`

**What's new in this version**: the release's notes, shortened.

**Features** (one per line, up to 20):

```
Always-on-top widget with 5-hour and weekly Claude limits
Forecast of when you'll hit the limit at your current pace
Instant updates from Claude Code with the optional live feed
Pace coaching to make it to the reset
Reopen a Claude Code session when its limit resets
Plan fit advice after a week of use
Notifications at 80% and 95%
Per-project token usage
Tray icon that fills with your usage
No account, no telemetry, open source
```

**Search terms** (up to 7): `Claude`, `Claude Code`, `usage`, `rate limit`, `token`, `widget`, `developer`

**Screenshots**: at least one, PNG, 1366×768 or larger. `docs/pill.png` and `docs/panel.png` are too small on their own: take full-screen screenshots (Win+PrtScn) with the widget on a desktop, one compact and one expanded.

**Store logos**: optional. Skip them; the package's logo is used.

**Copyright and trademark info**: `© 2026 Shawal Kabir Chy. Claude is a trademark of Anthropic; Burnrate is not affiliated with Anthropic.`

### Submission options: notes for certification

The package uses three restricted capabilities, and certification asks why. Paste this:

```
Burnrate is a desktop widget (Tauri/Rust, full trust) for developers who use Claude Code, Anthropic's command-line tool.

runFullTrust: it is a Win32 desktop app.

unvirtualizedResources (FileSystemWriteVirtualization and RegistryWriteVirtualization disabled): Burnrate works with Claude Code's real files. With the user's consent (the "Live feed" option in the tray menu, off by default) it sets the statusLine entry in %USERPROFILE%\.claude\settings.json so Claude Code runs Burnrate's relay (burnrate-statusline.exe, exposed through an app execution alias). The relay is started by Claude Code, outside Burnrate, and writes small status files to %APPDATA%\dev.burnrate.widget, which the widget reads; both must see the same real folder. The "Reopen at reset" feature starts Claude Code in a terminal, which must run against the user's real AppData, not a virtualized copy. Burnrate also shares this folder with its non-Store version, so users who switch keep their settings.

How to test: the app needs Claude Code (https://docs.claude.com/en/docs/claude-code) signed in with a Claude Pro or Max plan. Without it, the widget shows "Sign in to Claude Code" and the tray menu still works. Network use: only api.anthropic.com, to read the signed-in user's plan usage. Source: https://github.com/shawalkabirchy/burnrate
```

Then **Submit to the Store**. Certification usually takes 1 to 3 business days. Partner Center emails you if something fails, with the reason.

## Every release after that

1. Push the version tag as usual. The workflow builds the installer and the `.msix`.
2. In Partner Center, *Update* the submission, replace the package with the new `.msix`, update *What's new*, and submit.

The Store version needs a higher version each time (it comes from `package.json`).

## Testing the package locally

The test package (built while `msix/identity.json` is empty) isn't signed. To try it before submitting:

1. Turn on **Developer Mode**: Settings > System > For developers.
2. Quit Burnrate if it's running (the installer version and the Store version share settings and the single-instance lock).
3. In PowerShell: `Add-AppxPackage -Register "<repo>\target\msix\layout\AppxManifest.xml"`
4. Start **Burnrate Widget** from the Start menu. Check *Start with Windows* and the live feed (`~/.claude/settings.json` should point at `~/AppData/Local/Microsoft/WindowsApps/burnrate-statusline.exe`).
5. Remove it: `Get-AppxPackage Burnrate.Test | Remove-AppxPackage`

## Known differences from the installer version

- **Uninstalling doesn't restore your statusline.** An MSIX package can't run code when it's removed. Turn off *Live feed from Claude Code* in the tray before uninstalling. If you forget, Claude Code's statusline shows nothing until you remove the `statusLine` entry from `~/.claude/settings.json`, or restore `settings.json.burnrate-backup`.
- If you turn *Start with Windows* off in Windows Settings, only Settings can turn it back on. Burnrate opens that page when you try.
