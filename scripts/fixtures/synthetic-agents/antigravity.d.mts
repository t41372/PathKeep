/** What the Antigravity fixtures hold, as a spec looks for it. */
export const ANTIGRAVITY: {
  main: string
  child: string
  encrypted: string
  /** The annotation's title, which wins over the catalogue's. */
  mainTitle: string
  /** The catalogue's title for the encrypted conversation. */
  encryptedTitle: string
  prompt: string
  reply: string
  /**
   * The tool call the reply makes, in the reply's step, and the result it
   * gets, in the next step (`coordinator.sql`).
   */
  callId: string
  callName: string
  result: string
}

/** Writes Antigravity's two folders under `home` and returns them. */
export function writeAntigravity(home: string): { cli: string; ide: string }

/** Deletes Antigravity's folders, as uninstalling it with its data would. */
export function removeAntigravity(home: string): void
