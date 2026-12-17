/**
 * Takes the recording computer out of the recording: rewrites where things
 * were to a Mac user's own folders, then refuses any file that still says
 * where it was made.
 *
 * Responsible for: the rewrites, and the scans that stop a recording:
 * anything that names the recording computer, a folder the Mac user does
 * not have, a Git remote none of the synthetic projects has, and the same
 * in a record's or an attachment's bytes, which can't be rewritten. Not
 * responsible for: which folders are rewritten and what names the computer
 * (`record.ts` knows the run and the computer), or which conversations the
 * recording holds (`guard.ts`).
 */

/** What `scrubber` rewrites and what it looks for. */
export interface Where {
  /**
   * The run's folders as this computer spells them, each with the Mac
   * folder written in its place.
   */
  folders: (readonly [from: string, to: string])[]
  /** Other text rewritten after the folders. */
  words: (readonly [from: string, to: string])[]
  /** What would say where the recording was made, in any file. */
  telling: string[]
  /** The Mac user's home folder: every folder an answer names is in it, or the app's. */
  home: string
  /** The synthetic projects' Git remotes: the only ones the Mac user has. */
  remotes: string[]
}

/**
 * A Git remote however it is written: no scheme, no user before the host,
 * `/` after the host, no `.git`, any case (`git@host:a/b.git` and
 * `https://host/a/b` are one).
 */
const remoteKey = (url: string) =>
  url
    .replace(/^[a-z+]+:\/\//i, '')
    .replace(/^[^@/]+@/, '')
    .replace(/^([^/:]+):(?!\d+\/)/, '$1/')
    .replace(/\.git$/, '')
    .toLowerCase()

/**
 * A path on a disk, not a web address's path (`/activities/1001`): it
 * starts where a Mac's or a Linux computer's folders do.
 */
const onDisk =
  /^\/(Users|home|root|tmp|private|var|Volumes|mnt|media|opt|srv|run|nix|usr|etc|Applications|Library|System)(\/|$)/

/** Where `needle` is in `text`, up to three places, each with what is around it. */
function placesOf(text: string, needle: string): string[] {
  const found: string[] = []
  for (
    let at = text.indexOf(needle);
    at !== -1 && found.length < 3;
    at = text.indexOf(needle, at + needle.length)
  )
    found.push(`…${text.slice(Math.max(0, at - 60), at + needle.length + 40)}…`)
  return found
}

export function scrubber({ folders, words, telling, home, remotes }: Where) {
  // The longest first, so a folder inside another is not rewritten alone.
  const longest = [...folders].sort((a, b) => b[0].length - a[0].length)
  const own = new Set(remotes.map(remoteKey))

  const rewritten = (text: string) => {
    for (const [from, to] of longest) text = text.replaceAll(from, to)
    for (const [from, to] of words) text = text.replaceAll(from, to)
    return text
  }

  /**
   * A folder or Git remote the text names that the Mac user does not
   * have: every folder is their own or the app's, every remote one of the
   * synthetic projects'.
   */
  const strangers = (text: string) => {
    const found: string[] = []
    JSON.parse(text, (key, value: unknown) => {
      for (const item of Array.isArray(value) ? value : [value]) {
        if (typeof item !== 'string') continue
        if (
          /(folder|path|dir|home|toplevel|cwd|location|root)s?$/i.test(key) &&
          onDisk.test(item) &&
          !item.startsWith(`${home}/`) &&
          item !== home &&
          !item.startsWith('/Applications/PathKeep.app')
        )
          found.push(`${key}: ${item}`)
        if (/^remotes?$/i.test(key) && !own.has(remoteKey(item)))
          found.push(`${key}: ${item}`)
      }
      return value
    })
    return [...new Set(found)]
  }

  return {
    /**
     * `content` as the text of the recording's file `name`, rewritten.
     * Throws if anything in it still says where it was made, or names a
     * folder or remote the Mac user does not have.
     */
    file(name: string, content: unknown): string {
      const text = rewritten(JSON.stringify(content))
      const leaks = telling.flatMap((needle) =>
        placesOf(text, needle).map((where) => `${needle} in ${where}`),
      )
      if (leaks.length > 0)
        throw new Error(
          `${name} still says where it was made:\n  ${leaks.slice(0, 8).join('\n  ')}`,
        )
      const odd = strangers(text)
      if (odd.length > 0)
        throw new Error(
          `${name} names folders or remotes the demo's owner does not have: ${odd.slice(0, 8).join('; ')}`,
        )
      return text
    },
    /**
     * Throws if a record's or an attachment's bytes, which are recorded as
     * they are, name the computer or any of `more`. Read as UTF-8 and as
     * Latin-1, so a path inside a binary file is found too.
     */
    bytes(what: string, bytes: Buffer, more: string[] = []) {
      const decoded = `${bytes.toString('utf8')}\n${bytes.toString('latin1')}`
      const leaks = [...telling, ...more].filter(
        (needle) => placesOf(decoded, needle).length > 0,
      )
      if (leaks.length > 0)
        throw new Error(
          `Not writing the recording: ${what} holds ${leaks.join(', ')} in bytes that can't be rewritten.`,
        )
    },
  }
}
