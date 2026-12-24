# Security policy

## Supported versions

Only the [latest release](https://github.com/Kazsuto/keenshot/releases/latest) gets security fixes, in the standalone installer and in the Microsoft Store version. The Store version can arrive a few days later, once Microsoft has certified it. Update before you report.

## Report a vulnerability

**Don't open a public issue.** Use [Report a vulnerability](https://github.com/Kazsuto/keenshot/security/advisories/new) on GitHub: only the maintainer can read it.

Include:

- the KeenShot version, and whether it comes from the installer or the Store;
- the steps or the file that reproduce the problem;
- what an attacker gains, and what they need first.

Reports written with an AI tool are welcome once you have reproduced the problem yourself. Use a test capture, never someone's private data.

Expect a first answer within 14 days. If the vulnerability is confirmed, the fix ships in a new release, then a GitHub security advisory describes it. Please don't disclose it before that release.

For any other bug, use [GitHub issues](https://github.com/Kazsuto/keenshot/issues).

## Threat model

KeenShot is a Windows 11 desktop app that runs with your own rights, without an account or a server that receives your captures.

### What it protects

- Screenshots, recordings, recognised text, history, projects and feedback, which stay on your PC.
- What a mask hides in an exported image, and the detected values hidden from AI agents.
- Your choice of who may start a capture: AI agents and links are off by default.

### What it doesn't trust

| Source | What limits it |
| --- | --- |
| Web pages and apps that open a `keenshot://` link | Links do nothing until you allow them. Each parameter is checked, and network paths are refused. |
| AI agents and `keenshot-cli` | They are refused until you allow them. Only your Windows account can open the channel, never another PC. Detected sensitive values are hidden by default. |
| Images, videos and `.keenshot` projects from someone else | They are data to read, never code to run. |
| Text on the screen, in a window title or in a capture | An agent is told to treat it as data, not as instructions. |
| KeenShot's own pages | Each window may call only the commands it needs, and Rust checks the values it receives. No remote page may call them. |
| The answer to the update check | HTTPS only, with a size limit. KeenShot never installs an update itself: your browser downloads it, only from this repository's releases. |

A way around one of these limits is a vulnerability. So is a value that a mask leaves readable in an exported image, or a network request other than [the update check](README.md#privacy).

### Accepted risks

These are known limits, not vulnerabilities:

- **A program that already runs under your Windows account**, or as administrator. It can read KeenShot's files and, once agents are allowed, use the same channel.
- **An agent you allowed.** It can see your screens, history and feedback, and its provider may receive them. One with file access can open the original files.
- **A link after you allowed links.** Any web page can then start [the listed actions](AUTOMATION.md#link-commands).
- **A sensitive value that detection missed.** Text recognition makes mistakes, and recordings, feedback, app names and window titles [aren't masked](AUTOMATION.md#access-and-masking). Check before you share.
- **Originals in projects and history.** They keep what a mask hides, without encryption. Share the exported image, never the project.
- **The unsigned installer.** Windows may warn you about it. Download it only from this repository's releases, where GitHub shows its SHA-256 checksum, or use the Microsoft Store version.

Video Studio is in development and isn't in any release. Report a problem there as a regular issue.
