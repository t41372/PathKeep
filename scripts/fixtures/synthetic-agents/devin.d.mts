/** What Devin's database holds, as a spec looks for it. */
export const DEVIN: {
  main: string
  other: string
  mainTitle: string
  otherTitle: string
  prompt: string
  /** The answer the session ended on: the main line's last row. */
  answer: string
  /** An answer on a branch the session left: not on the main line. */
  earlier: string
  /** The edit call and the file it changed. */
  callId: string
  callName: string
  file: string
  /** The line the edit added, as the change shows it. */
  added: string
  /** The subagent Devin keeps inside the session. */
  subagent: string
  task: string
  subagentReply: string
  walker: string
  walkerTask: string
  walkerRows: number
  walkerWords: string
  walkerLast: string
  otherPrompt: string
  otherReply: string
}

/** Where the app looks for Devin under the fake home. */
export function devinFolder(home: string): string

/** Writes Devin's database under `home` and returns its folder. */
export function writeDevin(home: string): { cli: string }

/** Deletes Devin's folder, as uninstalling it with its data would. */
export function removeDevin(home: string): void
