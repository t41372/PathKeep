# PathKeep v0.6.0

PathKeep v0.6.0 can also keep the conversations that coding agents leave on your computer (Claude Code, Codex, Pi, DeepSeek Harness, Antigravity and Devin) in the same archive as your browsing history. It stays off until you preview what would be saved and turn it on. Restoring, moving and repairing an archive also work differently now. AI remains optional.

## Before upgrading

**After this version opens your archive, PathKeep 0.5.0 and 0.4.0 can't open it.** On its first open, this version marks the archive's settings file with the new storage format and adds two empty stores for Agent conversations. From then on, PathKeep 0.5.0 or 0.4.0 quits while reading the settings file: no window appears and no message says why, and its automatic backups fail as well. It leaves your history and settings as they were. Encrypted and unencrypted archives behave the same way.

PathKeep 0.5.0 and 0.4.0 also can't import a file made with Settings › Storage › Move to another computer in this version. They refuse it before asking for its password, and their own archive is left unchanged. This version still opens files made by 0.4 and 0.5.

To go back to 0.5.0, use **Settings › Storage › Go back to PathKeep 0.5.0** before you install it. Installing 0.5.0 over this version without this step leaves 0.5.0 unable to start. Prepare… first shows what would move and changes nothing until you confirm. PathKeep 0.5.0 then sees all your browsing history, including what this version backed up, and can keep backing up. Your Agent conversations, and the safety copies and move files this version made, move into a folder next to the data folder, which 0.5.0's Delete all data doesn't reach. The semantic search index is removed, because 0.5.0 can't keep it; 0.5.0 builds a new one, sending every page to the embedding model again. Preparing isn't possible when that folder would be on another disk.

When you open this version again, it asks what to do with the conversations: Take them back, or Start without them. Start without them leaves Agent conversations off, so new ones aren't backed up until you turn them on again. If you changed the archive password in 0.5.0, taking them back also asks for the password it had when you prepared it. If you close PathKeep without choosing, nothing changes, and 0.5.0 can keep using the archive.

Upgrading from 0.5.0 doesn't rewrite your browsing history and shows no update screen. Agent conversations are off after upgrading. If PathKeep finds a supported tool's folder, a card on browsing Home offers Preview what would be saved. The first open also rebuilds the browsing search index once; on a large archive this takes a while, and search shows the index's progress meanwhile.

On Windows, this version sets automatic backup to start on battery power and to keep running when the computer is unplugged. A task installed by an earlier version no longer matches: the Backup page flags it, and Fix opens Settings › Schedule and background work, which says "The installed task does not match your settings". Choose Reinstall there.

## Changes

- **Agent conversations.** Claude Code deletes conversations older than 30 days by default; PathKeep keeps a copy. Turning it on starts with a preview that only counts files; you then choose which tools to save. PathKeep never writes to, moves or deletes anything in the tools' own folders. The Claude desktop app's local Cowork sessions are included with Claude Code.
- The Agent space has Insights, History, Projects and Backup. History lists and searches every saved conversation, and the reader shows each one with its subagents and tool calls. Continue copies a command to pick a conversation up in a terminal. Projects groups conversations by git repository, worktrees included. Insights shows work time, token use and costs. Conversations can be starred, archived, moved to the trash and put back, and exported as Markdown, a single HTML file, JSONL or the original files.
- Ask, semantic search and MCP each get their own switch for Agent conversations in Settings › Agent conversations › AI access. All three are off at first, and while they are off, no AI service or MCP client reads your conversations.
- If the file that holds saved conversations is damaged, the Agent Backup page says which file and offers a repair from that file or from a safety copy.
- **Data types.** Browsing history and Agent conversations are two kinds of data in one archive, each with its own pages. A switcher at the top of the navigation moves between them. Settings › Manage data types turns each one on, paused or off; neither pausing nor turning one off deletes anything. Background tasks for both appear at the bottom left.
- **Restore from a safety copy** brings back browsing history only. Agent conversations and Ask chats stay as they are now, and the archive keeps its current password and encryption. The browsing history a restore or an import replaces becomes a listed safety copy, and Free up space lists each safety copy on its own, none ticked at first. Settings › Storage can also make a safety copy on demand.
- **Importing a move file** still replaces browsing history, but it keeps this computer's Agent conversations and Ask chats and adds the file's. If it was the wrong file, Conversations added by imports in Settings › Storage moves what that import added to the trash. Restoring the Before an import copy also puts back this computer's copies of browser history files and saved page text.
- Move files now carry your site categories and search engine rules, and saved page text can be found again on the other computer. They no longer carry safety copies; those stay on the computer that made them.
- **When PathKeep can't open an archive,** the window says why and what you can do: check for updates if a newer version changed it, rebuild a missing or damaged settings file, add an empty file that is missing, restore from a safety copy, or finish a Delete all data that PathKeep 0.5 left unfinished. The folder path and error details can be copied.
- Delete all data now waits for a backup that is running to finish, instead of deleting under it.
- A data folder on a FAT32 or exFAT disk gets a notice that a power cut while PathKeep writes can lose a file.
- The In-app static model downloads only while AI and semantic search are on and that model is chosen. Turning either off, or choosing another service, stops the download. Another window shows a download already in progress, the screen says "Stopping the download…" until it has stopped, and a connection that stops sending data ends with an error you can retry.
- A saved AI service key is sent only to the server it was saved for. If you change the address to another server, the key isn't sent there; enter that server's key instead.
- Semantic search keeps one vector per page instead of one per visit. An update after a backup reads only the pages that changed, and nothing when nothing changed; the index is encrypted when the archive is. After upgrading from 0.5.0, the first build moves the old index's page vectors over, without sending those pages to the embedding model again; the searches you made on search engines are sent once more. An index that 0.5.0 said was made from an older version of the page text can't be moved: build a new one in Settings › AI, which embeds every page again. Until then, search finds pages by their words only. A page whose title or summary changed is indexed again; before, its visits kept pointing at the old text.
- Semantic search keeps its browsing index on disk when turned off; Settings › AI and Free up space can now delete it.
- **Searching the archive now starts on Enter or the search button.** This holds for browsing History, Agent History, search in a conversation and ⌘K: each search covers the whole archive, so it no longer runs again on every keystroke. Filters over a list already on screen still update as you type. Search boxes no longer autocorrect, capitalize or check spelling.
- Browsing search on a large archive is much faster: sorting, counts and filters such as oldest first, `site:` and date ranges are mostly answered from the search index, and a search with a typo reads only the pages that could match.
- When nothing matches the exact words and PathKeep looks for similar spellings, the screen says so right away, and you can stop or change the words; results found that way are marked as similar spellings.
- Without Full Disk Access on macOS, onboarding, Backup's sources and Home name every browser the system keeps PathKeep out of, not only Safari.
- Home's backup status follows the last browsing backup that finished: a partial, failed or interrupted run no longer reads as fine, and the last complete backup is named under it.
- With a time range chosen, the numbers at the top of Insights show whole. Before, one that did not fit read "1.…". How much each changed is now on a line under it.
- Home's "On this day" no longer shows an English sentence in a Chinese interface. The first label under Home's 30-day chart and under a day's hourly chart is no longer cut off.
- Remember in the system keychain on the unlock screen and the setting are now the same thing. Before, Settings could say the key wasn't remembered while every launch still unlocked on its own.
- On Windows, restoring from a safety copy, exporting or importing a move file, and turning encryption on or off failed in v0.5.0. This is fixed. Updating the In-app model on Windows no longer fails because its files are in use.
- On Windows and Linux, every screen, including onboarding, lock, start-up and recovery, has the window buttons and can be dragged. KDE Plasma on Wayland no longer shows a second title bar.
- Open windows show the result of a scheduled backup. With the Linux AppImage, automatic backup and the MCP command point to the AppImage file itself, not a temporary location that disappears when the app closes.

## Known limitations

- A single Agent conversation can't be deleted permanently, several can't be archived or deleted at once, and one data type's saved data can't be deleted on its own. The trash only hides conversations: they stay in the archive and are still backed up. Delete all data is the only way to remove them.
- Undoing a wrong import doesn't remove the Ask chats it added. Delete them in Ask.
- Only Claude Code, Codex, Pi, DeepSeek Harness, Antigravity and Devin are supported. PathKeep looks for their conversations in each tool's usual folder. A folder set with CLAUDE_CONFIG_DIR, CODEX_HOME, PI_CODING_AGENT_DIR or DSH_HOME is used only when PathKeep itself was started with that variable set, which opening it from the Dock, the Start menu or an app launcher doesn't do. Add such a folder yourself in the Agent space: **Backup › Add another folder…**.
- Images that Codex generated and PDFs pasted into Claude Code are saved, but the reader and the HTML export don't show them. The Markdown export puts text a tool added, such as a notification, under “You”.
- On macOS and Linux, PathKeep quits right after starting if the data folder's path is longer than about 88 characters. The default location isn't affected.
- Backing up a browser that is open may wait for a readable copy, and may add a note or warning about reading that copy.
- With encryption on, some files are still stored unencrypted, among them saved page text, the copies of browser history files that backups keep, and a semantic search index from 0.5.0 until it's moved or a new one replaces it.
- At 14.4M visits, some first Insights reads take a minute or more, and changing a site's category is slow.

## Download and install

The package set covers Apple Silicon and Intel Macs, Windows x64, and Linux x64. Windows installers remain unsigned preview builds; Linux packages remain preview builds. Safari needs Full Disk Access on macOS. Firefox support remains history-only; Atlas and Comet support remains limited to their validated macOS history profiles.

These preview packages are unsigned. Installation is manual; in-app automatic updates are unavailable. macOS may block the downloaded app. After every update, macOS no longer recognizes PathKeep’s Full Disk Access, although the list in System Settings still shows it switched on: Safari and every other browser macOS guards can’t be read, and backups are incomplete until it is granted again. In System Settings › Privacy & Security › Full Disk Access, remove PathKeep with −, add it again with +, then reopen PathKeep. macOS 27.3 and later warns you when you add it: choose Bypass System Protections, not Choose Folders, confirm each item, then click Turn On Full Disk Access. Home says when this is needed and shows the steps. If the archive password is kept in the keychain, macOS also asks whether the new version may use it. Choose Always Allow; until then, automatic backups can't open an encrypted archive. Windows may show Unknown Publisher or a SmartScreen prompt.

Verify downloaded files against `SHA256SUMS.txt` and `RELEASE-MANIFEST.json`. These preview packages do not include updater signatures or `latest.json`.

The JavaScript lockfile audit reported zero advisories. The Rust audit passed with ten documented exceptions.
