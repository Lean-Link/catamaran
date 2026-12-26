# Desktop test helpers (Windows PowerShell)

Small scripts for checking the running app (and observing Total Commander from outside) without
a test framework. They are DPI-aware (this machine runs at 125%) and capture a window's own
pixels with PrintWindow, so overlapping windows don't spoil a picture.

## drive.ps1: drive the Catamaran window

Brings the window titled `Catamaran` to the front (and stops if it can't), then runs steps:

```powershell
.\scripts\win-test\drive.ps1 "KEYS:{F10}" "WAIT:200" "KEYS:{RIGHT 5}" "KEYS:{ENTER}" "SHOT:options"
```

- `KEYS:<SendKeys text>`: `%` Alt, `^` Ctrl, `+` Shift, `{F3}`, `{DOWN 3}`, `%{F4}` …
- `TYPE:<text>`: types text literally
- `CLICK:x,y`: left click at window coordinates (physical pixels)
- `ALTTAP`: a real Alt press and release (opens the menu bar)
- `WAIT:<ms>`
- `SHOT:<name>`: saves `<name>.png` to `$env:CATAMARAN_SHOTS` (default `%TEMP%\catamaran-shots`)

SendKeys sends no scan codes, so numpad keys can't be tested this way.

## plan-client.mjs: an MCP client that proposes a plan

```powershell
node scripts\win-test\plan-client.mjs src-tauri\target\debug\catamaran-mcp.exe C:\some\scratch\folder
```

Starts `catamaran-mcp` over stdio as an AI client would, lists the folder, proposes "Sort these
files into folders by year" (`plan_propose`) and prints `plan_status` until the plan is applied
or dropped in Catamaran. It changes no file itself. Catamaran must be running; it asks "Allow AI
control?" on the first call. Use a scratch folder.

## sample-window.ps1: picture and colours of any window

```powershell
.\scripts\win-test\sample-window.ps1 -Title "Total Commander*" -Out tc.png -Points "menubar=600,50","path=400,139"
```

Sends no input. Pass `-Points` as one comma-separated list (separate arguments would bind to
`-Out`). Prints `#rrggbb` at each point.

## tc-keys.ps1: navigation keys to another window

```powershell
.\scripts\win-test\tc-keys.ps1 -Title "Total Commander*" -Keys "{HOME}","{DOWN 3}"
```

Stops before each key if that window isn't in front. Use only with the user's OK, and only
navigation keys: Total Commander's settings must never change.
