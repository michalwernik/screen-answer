# Screen Answer

[![Build](https://github.com/michalwernik/screen-answer/actions/workflows/build.yml/badge.svg)](https://github.com/michalwernik/screen-answer/actions/workflows/build.yml)
[![Latest release](https://img.shields.io/github/v/release/michalwernik/screen-answer)](https://github.com/michalwernik/screen-answer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/michalwernik/screen-answer/total)](https://github.com/michalwernik/screen-answer/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Screen Answer is a Rust desktop app for practicing multiple-choice questions. Press a shortcut to send a screenshot to an image-capable AI model. The suggested answer appears in the system tray as digits or dots. Check it against your own answer key.

> **Before you capture:** the app sends the **entire active monitor**, including other windows and notifications, to your chosen API provider. Close sensitive content first. You need your own API key, and requests may incur charges.

## Get started

| Platform | Download | Requirements |
| --- | --- | --- |
| Windows | [screen-answer.exe](https://github.com/michalwernik/screen-answer/releases/latest/download/screen-answer.exe) | Windows 10 or 11, x64 |
| Linux | [screen-answer-linux-x86_64](https://github.com/michalwernik/screen-answer/releases/latest/download/screen-answer-linux-x86_64) | x86-64, Niri, grim with JPEG support, session D-Bus and a StatusNotifierItem tray |

On Windows, run the executable as a regular user. It is unsigned; do not disable system security. On Linux, run:

```sh
chmod +x screen-answer-linux-x86_64
./screen-answer-linux-x86_64
```

Choose a provider and model, then enter your API key in the hidden field. Screen Answer uses Windows Credential Manager or Linux Secret Service by default. Launch with `--session-only` to keep the key in memory for one session.

**New in the 0.2.0 source build:** Quick Setup defaults to Print Screen and one answer in digits. Open the app again to change settings, pause or stop. Use `--settings` to open the [settings menu](GUIDE.md#settings-menu) directly. The 0.1.5 download still uses the full wizard.

See the [full guide](GUIDE.md) for upgrades, shortcuts, key removal, troubleshooting and testing. [Changelog](CHANGELOG.md) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md)
