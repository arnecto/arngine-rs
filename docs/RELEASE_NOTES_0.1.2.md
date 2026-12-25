# arngine 0.1.2

A test build for two players on one local network.

## New

- Two players, one car each: `slice.exe --net-host 47000` on one computer, `slice.exe --net-join <address of the host>` on the other. Both computers need the files of this zip. The host's firewall has to allow the program.
- The `script` library (Luau) is in the source code. The programs do not run scripts yet.

## Network limits

- For a trusted local network only: packets are not encrypted or signed. Do not use it over the internet.
- Tested between two computers (a laptop on Wi-Fi and an old PC with a GT 640 on Ethernet, same router): the game worked and the two stayed in step.
- On Wi-Fi, `--net-delay 3` or `4` on the host may be needed.
- There is no pause, and the editor is off in a network game.

## Known limits

Windows x64 only; game logic in Rust only; the programs are not signed, so Windows may warn before running them.

## Licence

MIT OR Apache-2.0. Third-party notices are in the zip.
