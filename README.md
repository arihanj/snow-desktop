# Snow Desktop

Snow over your whole screen. It piles up on the taskbar and on your windows, and you can roll it into snowballs and build snowmen.

One small program for Windows 11, written in Rust with plain Win32. It needs no admin rights, never uses the internet and collects nothing.

[Download `SnowDesktop.exe`](https://github.com/arihanj/snow-desktop/releases/latest/download/SnowDesktop.exe) and start it. There is nothing to install. The file is not signed, so Windows may warn you the first time. If you would rather not trust a download, you can [build it yourself](#building-it).

## Playing

- **Roll a snowball:** drag along a pile. The ball grows and clears the snow behind it.
- **Build a snowman:** drop a ball on one that is bigger or the same size. Two balls get a face and arms, three get a scarf.
- **Throw:** grab a ball or a snowman, swing the mouse and let go.
- **Break it:** double-click a ball or a snowman.
- **Shake snow off:** move or close the window it lies on.

Snow only gathers on windows that are not maximised. The snow at the bottom of the screen can be grabbed where no window covers it. Everywhere else, clicks go straight through the snow.

## The menu

Click the snowflake next to the clock. Windows may have put it behind the `^` arrow; drag it out to keep it in sight.

| Entry | What it does |
|---|---|
| Pause | Hides the snow and stops all work until you click it again |
| Snow amount | Light, medium or heavy |
| Wind | Lets the snow drift from side to side |
| Snowballs and snowmen | Off: they fall apart, and the snow never takes a click |
| Clear all snow | Removes piles, snowballs and snowmen |
| Start with Windows | Off unless you switch it on |
| Quit Snow Desktop | Closes it completely |

It also hides by itself during fullscreen apps, games, videos and slide shows, and while the PC is locked. With Windows' energy saver on, it runs at half the frame rate on battery.

## Good to know

- It snows on the main monitor only.
- If you move `SnowDesktop.exe` to another folder, switch "Start with Windows" on again.
- Snow piles, snowballs and snowmen are not saved when you quit.

## Removing it completely

1. In the menu, untick **Start with Windows** if it is ticked, then choose **Quit Snow Desktop**.
2. Delete `SnowDesktop.exe`.
3. Delete the settings, if you ever changed any. In PowerShell:

   ```powershell
   Remove-Item "$env:APPDATA\SnowDesktop" -Recurse
   ```

4. Only if you skipped step 1, remove the start entry:

   ```powershell
   Remove-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" SnowDesktop
   ```

5. If you installed Rust only to build this app, the next command removes it again, including the folders `.cargo` and `.rustup` in your user folder. It asks before it does so:

   ```powershell
   & "$env:USERPROFILE\.cargo\bin\rustup.exe" self uninstall
   ```

6. Delete this folder with the source code.

Windows keeps its own list of every tray icon it has shown, with the name and location of the program. That entry is harmless and belongs to Windows.

## Building it

You need [Rust](https://rustup.rs). The app is built and tested with version 1.100.1 for `x86_64-pc-windows-gnullvm`, which does not need Visual Studio:

```powershell
rustup toolchain install 1.100.1-x86_64-pc-windows-gnullvm
```

Then run this in the project folder:

```powershell
cargo +1.100.1-x86_64-pc-windows-gnullvm build --release
```

The result is `target\release\SnowDesktop.exe`. Copy it wherever you like. If it is running from there, quit it before you build again.

`cargo test` with the same `+` part checks how the snow behaves.

The scripts in `tools` measure memory and CPU and test the app on the real screen. The tests move the mouse and open their own windows, so leave the PC alone while they run.

## License

[MIT](LICENSE)
