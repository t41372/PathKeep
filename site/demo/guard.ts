/**
 * Keeps real Agent conversations out of the demo's recording. The final
 * recording is made on a computer whose own `~/.claude`, `~/.codex` and
 * the rest are full of real conversations, and the backend reads those
 * whenever it is not pointed elsewhere; so `record.ts` runs these checks,
 * each of which stops the recording:
 *
 * - before the backend starts: the Agent tools' home it is given is the
 *   fake one this run just wrote, holding only what the fixture wrote
 *   (`freshAgentHome`, `pointsAtAgentHome`);
 * - before anything is saved: every folder the backend itself says it
 *   would read is inside that home (`readsOnlyFrom`);
 * - before the recording is written: the archive holds exactly the
 *   fixture's conversations (`sameConversations`), and every conversation
 *   the recording names is one of them (`namesOnly`).
 *
 * Responsible for: those checks, as plain functions over what they are
 * given, so each can be tried with what it must refuse. Not responsible
 * for: asking the backend (`record.ts`), or anything about the browsing
 * side, which the leak scan in `scrub.ts` covers with the rest.
 */
import { existsSync, readdirSync, realpathSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'
import type { PresentableAgents } from '../../scripts/fixtures/synthetic-agents.mjs'

/** Whether `inner` is `outer` or inside it, by path, both resolved. */
export function inside(inner: string, outer: string) {
  const relative = path.relative(outer, inner)
  return (
    relative === '' ||
    (!relative.startsWith('..') && !path.isAbsolute(relative))
  )
}

function filesUnder(folder: string): string[] {
  if (!existsSync(folder)) return []
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => !entry.isDirectory())
    .map((entry) => path.join(entry.parentPath, entry.name))
}

/**
 * The fake home is the folder this run made (`made`, created empty just
 * before the fixture wrote into it), outside the real home and any git
 * checkout, and each tool's folder in it holds exactly the files the
 * fixture says it wrote there: nothing planted, nothing left from before.
 */
export function freshAgentHome(agents: PresentableAgents, made: string) {
  const home = agents.home
  const fail = (why: string) => {
    throw new Error(
      `Not recording: the Agent tools' home ${home} ${why}. The recording must read the synthetic conversations only.`,
    )
  }
  if (home !== realpathSync(made)) fail(`is not the folder this run made`)
  const ownHome = realpathSync(homedir())
  if (inside(home, ownHome) || inside(ownHome, home))
    fail(`overlaps your own home folder ${ownHome}`)
  for (let at = home; ; at = path.dirname(at)) {
    if (existsSync(path.join(at, '.git')) && at !== home)
      fail(`is inside a git checkout (${at})`)
    if (path.dirname(at) === at) break
  }
  for (const [root, facts] of Object.entries(agents.tools)) {
    const folder = agents.roots[root as keyof typeof agents.roots]
    if (!inside(folder, home)) fail(`has its ${root} folder outside it`)
    const written = new Set(facts.files.map((file) => file.path))
    const there = filesUnder(folder)
    const planted = there.filter((file) => !written.has(file))
    const missing = [...written].filter((file) => !there.includes(file))
    if (planted.length > 0)
      fail(`holds files the fixture did not write: ${planted.join(', ')}`)
    if (missing.length > 0)
      fail(`lacks files the fixture wrote: ${missing.join(', ')}`)
  }
  for (const entry of readdirSync(home)) {
    const at = path.join(home, entry)
    const expected =
      Object.values(agents.roots).some((root) => inside(root, at)) ||
      agents.projects.some((project) => inside(project.folder, at))
    if (!expected || !statSync(at).isDirectory())
      fail(`holds ${entry}, which the fixture did not write`)
  }
}

/** The environment the backend starts with sends every Agent tool folder to `home`. */
export function pointsAtAgentHome(
  env: Record<string, string | undefined>,
  home: string,
) {
  if (env.CHB_AGENT_TOOLS_HOME !== home)
    throw new Error(
      `Not recording: the backend would read the Agent tools under ${env.CHB_AGENT_TOOLS_HOME === undefined ? 'your own home folder' : env.CHB_AGENT_TOOLS_HOME}, not the synthetic ones in ${home}.`,
    )
}

/**
 * Every folder the backend says it would read (a detection's or a look's
 * `path`) is inside the fake home. This is the check that holds even if
 * the backend ignored where it was pointed.
 */
export function readsOnlyFrom(
  folders: { tool?: string; path: string }[],
  home: string,
  asked: string,
) {
  const outside = folders.filter((folder) => !inside(folder.path, home))
  if (outside.length > 0)
    throw new Error(
      `Not recording: ${asked} names folders outside the synthetic home ${home}: ${outside.map((folder) => `${folder.tool ?? '?'} ${folder.path}`).join(', ')}.`,
    )
  if (folders.length === 0)
    throw new Error(`Not recording: ${asked} names no Agent tool folder.`)
}

/** A saved conversation, as the backend lists it and its header names it. */
export interface SavedConversation {
  id: string
  harness: string
  nativeSessionId: string | null
  /** Subagents, by their own ids. */
  children: string[]
}

/**
 * The archive holds the fixture's conversations and no others: the same
 * tool and native id for each, and as many subagents in all.
 */
export function sameConversations(
  saved: SavedConversation[],
  agents: PresentableAgents,
) {
  const key = (tool: string, id: string | null) => `${tool} ${id}`
  const written = new Set(
    agents.conversations.map((c) => key(c.tool, c.nativeId)),
  )
  const kept = new Set(saved.map((c) => key(c.harness, c.nativeSessionId)))
  const extra = [...kept].filter((k) => !written.has(k))
  const lost = [...written].filter((k) => !kept.has(k))
  const subagents = agents.conversations.reduce(
    (sum, c) => sum + c.subagents.length,
    0,
  )
  const children = saved.reduce((sum, c) => sum + c.children.length, 0)
  const problems = [
    extra.length > 0 &&
      `${extra.length} the fixture did not write (${extra.slice(0, 5).join(', ')})`,
    lost.length > 0 &&
      `${lost.length} of the fixture's missing (${lost.slice(0, 5).join(', ')})`,
    saved.length !== kept.size &&
      `${saved.length - kept.size} saved twice under one native id`,
    children !== subagents &&
      `${children} subagents where the fixture wrote ${subagents}`,
  ].filter(Boolean)
  if (problems.length > 0)
    throw new Error(
      `Not writing the recording: the archive's conversations are not the fixture's: ${problems.join('; ')}.`,
    )
}

/**
 * Every conversation id the recording names is one the archive saved from
 * the fixture. `named` maps each id to where the recording names it.
 */
export function namesOnly(
  named: Map<string, string>,
  saved: SavedConversation[],
) {
  const known = new Set(saved.flatMap((c) => [c.id, ...c.children]))
  const strangers = [...named].filter(([id]) => !known.has(id))
  if (strangers.length > 0)
    throw new Error(
      `Not writing the recording: it names conversations that are not the fixture's: ${strangers
        .slice(0, 5)
        .map(([id, where]) => `${id} (${where})`)
        .join(', ')}.`,
    )
}
