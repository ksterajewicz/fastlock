# fastlock desktop

The desktop app for fastlock, built with Electron. It is only a front end: it
runs the `fastlock` commands and shows their JSON output. It contains no
encryption code.

**Status:** early. Three screens work, and none of them takes a passphrase:

- **Inspect** (`fastlock inspect`) shows what a file is.
- **Verify** (`fastlock verify`) checks a file in memory. It first asks
  `fastlock inspect` what the file needs, and says so before you press
  anything. It always runs with `--no-input`, so it never waits for a prompt.
  It works for files that open with a key file that has no passphrase. A file
  protected by a passphrase is not checked, because the app cannot ask for
  one yet.
- **Passphrase** (`fastlock passphrase`) generates a passphrase.

Encrypt, decrypt and keys come next. Screens that take a passphrase wait for
the decision on how the passphrase reaches the program (open question 9 in
`AGENTS.md`).

## Run it

You need [Node.js](https://nodejs.org/) and a built `fastlock` program:

```
cargo build --release
cd desktop
npm install
npm start
```

The app looks for `fastlock` in this order: the `FASTLOCK_BIN` environment
variable, `target/release`, `target/debug`, then your `PATH`.

Run the tests with `npm test`. They run without a window. One test makes
real keys and checks Verify with a good key, a wrong key and a damaged file.
It needs the official [age](https://github.com/FiloSottile/age) program:
point `FASTLOCK_AGE` at `age`, with `age-keygen` in the same folder. Without
it, that test is skipped.

## How it is built

- `src/fastlock.js` runs the program without a shell and checks every input
  before it does.
- `src/main.js` owns the window and the few messages the page may send.
- `src/preload.js` is the only bridge: four named functions, no Node.js in
  the page.
- `src/renderer/` is the page. It loads nothing from outside and has a strict
  content security policy.

## Passphrase handling (proposal, not decided)

This is open question 9 in `AGENTS.md`. Nothing below is built yet, and no
screen takes a passphrase until the maintainer decides.

**What the program supports today.** `fastlock` reads a passphrase in two
ways only: an interactive prompt on the console, or `--passphrase-file
<path>`. Standard input is used for data (`-`), not for the passphrase. The
app has no console, so the prompt cannot be used. A passphrase must never go
into command-line arguments or environment variables (guarantee G3).

**The window never keeps the passphrase.** In every option the passphrase is
typed in the page, sent once to the main process, and cleared from the page
at once. Only the main process handles it, and it never logs it.

| Option | How it works | Trade-offs |
|---|---|---|
| A. Temporary file | The main process writes the passphrase to a private file in a new temporary folder, runs `fastlock --passphrase-file`, then overwrites and deletes the file. | Works with the program as it is. The passphrase touches the disk for a moment, and deleting a file does not erase it from an SSD. |
| B. New flag in the program | The maintainer adds a way to read the passphrase from standard input, for example `--passphrase-stdin`. The main process pipes it in. | Nothing touches the disk. Needs a change in the CLI and a decision about the flag (open question 1). |
| C. Prompt owned by the program | `fastlock` itself shows a small native prompt, so the web layer never sees the passphrase at all. | The strongest separation, and the most work. Windows-specific. |
| D. Hidden pseudo-console | The app fakes a console to answer the prompt. | Fragile, and hard to test. Not recommended. |

**Suggested path.** Aim for **B**. Until it exists, use **A**, written so that
it is easy to replace: one function in `src/fastlock.js` that takes the
passphrase and runs the command. For A, the file is created in a new folder
that only the current user can open, is overwritten and removed in a
`finally` block, and the passphrase is never written to a log or an error
message. The app and its docs must not claim that deleting the file erases
it. Option C can come later with the maintainer's agreement.
