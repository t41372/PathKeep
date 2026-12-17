# Support

PathKeep never sends reports by itself, so a bug report holds only what you put in it. This page says what helps, and what to leave out.

## Reporting a problem

1. Look in [TROUBLESHOOTING.md](./TROUBLESHOOTING.md) first.
2. Write down the steps that lead to the problem, and the exact message.
3. In **Settings → About**, press **Copy** next to **Copy diagnostics**. You get the version, your system, which features are on, the last backup and the last crash: no history, passwords or keys. **Show what is copied** lets you read it first.
4. Paste it into a [bug report](https://github.com/t41372/PathKeep/issues/new?template=bug-report.yml).

If something failed or PathKeep closed by itself, the logs help. **Settings → About** opens their folder with **Show logs**, and the crash reports' folder with **Show folder**. Read a file before you attach it: messages can name files and folders on your computer.

If PathKeep stops before you can reach Settings, the window that says why has **Copy the details**.

## What to leave out

- your archive, files made with **Move to another computer**, browser history files, Takeout exports and Agent conversation files
- passwords, passcodes and API keys
- screenshots of pages you'd rather keep to yourself

The paths in the diagnostics and logs usually contain your user name. Take it out if you don't want it to be public.

## For maintainers

- Say why you need a file, and ask for the smallest one that shows the problem.
- Ask for the record of a backup, a log or a crash report before anything from the archive.
- Remind people not to send secrets.
