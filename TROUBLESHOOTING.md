# Troubleshooting

What to do when PathKeep warns you about something or doesn't do what you expect. Words in **bold** are what the app shows.

Three places to look first:

- **Home** lists what needs you under **Needs your attention**, with a button that opens the place to fix it.
- **Backup** lists recent backups. Open one to see what it read, what it skipped and why.
- **Settings → About → Check the archive** looks for missing files and broken records, and changes nothing. If it finds a problem it offers **Repair**, which rebuilds the records it can and doesn't delete your history.

If this page doesn't help, [SUPPORT.md](./SUPPORT.md) says how to report the problem and what to leave out.

## Reading your browsers

### "Allow Full Disk Access to back up Safari"

macOS keeps some browsers' history from other apps. Add PathKeep in System Settings → Privacy & Security → Full Disk Access, then back up again. You may have to do this again after updating PathKeep, because its packages are unsigned.

### "PathKeep can't read" another browser

Your system doesn't let PathKeep open the browser's folder. **Backup** names the folder. Change its permissions, then press **Rescan**.

### A browser isn't listed

PathKeep looks for the [browsers it knows](./README.md#browsers), installed for your user. After installing one, press **Rescan** in **Backup**.

## Automatic backups

### "The scheduler needs attention"

The scheduled job on your computer isn't the one PathKeep asked for, or the system hasn't let it run yet. Press **Repair** next to the message in **Backup**.

### Backups work when you start them, but not on their own

If the archive is encrypted, a background backup needs the password from the system keychain. Turn on **Settings → Security → Save password in the keychain**.

On macOS, each new version of PathKeep has to be allowed to use the saved password. Choose **Always Allow** when macOS asks. Until then, automatic backups can't open an encrypted archive.

### Linux

You turn the timer on yourself. **Backup** shows the two systemd files and the command to run.

## Opening the archive

### PathKeep asks for the password every time

Choose **Remember in the system keychain** where you type it, or turn on **Save password in the keychain** in **Settings → Security**. If PathKeep says the keychain isn't available, which happens on some Linux desktops, you have to type the password each time, and automatic backups can't open the archive.

### The window says it can't open the archive

It also says why, whether anything was changed, and what you can do: check again, restart, restore from a safety copy, or rebuild the settings file. Leave the files in the data folder where they are. **Copy the details** copies the error for a report.

If it says the archive was updated by a newer PathKeep, install the newer version.

### You forgot the archive password

Nobody can reset it, PathKeep included. If the password is saved in this computer's keychain, PathKeep still opens the archive here, so don't delete anything.

### "That is not the current password"

Changing the archive password, or turning encryption off, asks for the current one and checks it against the archive. It's the archive password, not the App Lock passcode. PathKeep asks for it even when the keychain opens the archive for you.

### Going back to PathKeep 0.5.0

0.5.0 can't open an archive that 0.6 has opened. Use **Settings → Storage → Go back to PathKeep 0.5.0** before you install it. The [release notes](./docs/plan/releases/v0.6.0/notes.en.md) have the details.

## App Lock

App Lock is a passcode in front of the window. It doesn't encrypt anything, and it isn't the archive password.

### You forgot the passcode

On the lock screen, press **Forgot passcode?**. It shows the hint you saved, if there is one.

There is no reset button, because one that works on a locked window would let anyone past the lock. To turn App Lock off:

1. Quit PathKeep.
2. Open `config.json` in PathKeep's data folder. The lock screen shows the path and can open the folder; on macOS it is `~/Library/Application Support/com.yi-ting.pathkeep`.
3. Under `"appLock"`, change `"enabled": true` to `"enabled": false` and save.
4. Open PathKeep. Your archive and its password are as they were. Set a new passcode in **Settings → Security** if you want the lock back.

### It locks too often

Pick a longer time in **Settings → Security → Auto-lock**.

### There is no Touch ID button

Touch ID works on macOS only, and has to be turned on in **Settings → Security**. macOS can make it unavailable for a while; the passcode always works. On Windows and Linux, App Lock uses the passcode.

## Agent conversations

### A tool's conversations aren't found

PathKeep looks in each tool's usual folder. If you moved it, with `CLAUDE_CONFIG_DIR` or `CODEX_HOME` for example, add the folder yourself: in the Agent space, **Backup → Add another folder…**.

### "Done, but not everything was saved"

Open that backup under **Recent backups**. It says what wasn't saved and why; everything else was. Files that kept changing while PathKeep read them are left for the next backup.

### "Kept as raw files"

The tool wrote those conversations in a format this version of PathKeep can't read. Their files are saved in the archive, but you can't open the conversations.

### "Some saved conversations can't be read right now"

Press **Repair conversations…**. PathKeep first checks what it can bring back, which changes nothing, and then shows your choices. Browsing history isn't affected.

## Search, Insights and AI

### Insights or search look out of date

PathKeep updates them in the background after each backup. **Settings → Schedule and background work** shows what is running, waiting or failed. **Try again** runs failed work again, and **Rebuild** brings Insights up to date with your whole history.

### Ask or semantic search can't reach a model

Press **Test connection** on the service in **Settings → AI**; the message says what is wrong. LM Studio and Ollama have to be running, and their address usually ends in `/v1`, like `http://localhost:1234/v1`.
