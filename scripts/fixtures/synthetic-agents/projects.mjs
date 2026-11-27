/**
 * Responsibilities: the fake home's layout: where each tool keeps its history
 * under the home, the project folders the conversations name or a Cowork
 * session picked, the git repository with a linked worktree, and a second
 * repository.
 * Not responsible for: conversation files or their facts.
 */

import { mkdirSync, utimesSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { DAYS, dayAt } from './basics.mjs'

export const AGENT_TOOLS = ['claude-code', 'codex', 'pi', 'deepseek']

/**
 * The folders the library reads under a home (capture/defaults.rs): one per
 * tool, plus the Claude desktop app's data folder. Under `CHB_AGENT_TOOLS_HOME`
 * the app looks for all five directly beneath that one folder.
 */
export const ROOTS = {
  'claude-code': '.claude',
  codex: '.codex',
  pi: path.join('.pi', 'agent'),
  deepseek: '.dsh',
  'claude-desktop': 'Claude',
}

/** The keys of `ROOTS`; `claude-desktop` holds Claude Code conversations too. */
export const ROOT_KEYS = Object.keys(ROOTS)

/**
 * Project folders, under `<home>/code` unless they name another `base`.
 * `pathkeep` is a git repository and `pathkeep-search` a linked worktree of
 * it; `quilt-shop` is a repository of its own (`repository`) with a `docs`
 * folder; `old-prototype` is named by a conversation but never created.
 */
export const PROJECTS = {
  pathkeep: { folder: 'pathkeep', stacks: ['rust', 'web'] },
  'pathkeep-search': { folder: 'pathkeep-search', stacks: ['rust', 'web'] },
  tidepool: { folder: 'tidepool', stacks: ['rust'] },
  'notes-site': { folder: 'notes-site', stacks: ['web'] },
  ledger: { folder: '記帳本', stacks: ['python'] },
  'infra-scripts': { folder: 'infra-scripts', stacks: ['ops'] },
  'old-prototype': { folder: 'old-prototype', stacks: ['web'], gone: true },
  // The folder the person picked for a Cowork task in the Claude desktop app.
  'trip-notes': { folder: 'trip-notes', base: 'Documents', stacks: [] },
  // Only the Codex Desktop conversation of scenes/codex.mjs works here, so
  // Insights filtered to it count that conversation alone.
  'garden-plots': { folder: 'garden-plots', stacks: ['web'] },
  // Each of these holds one scene alone, for the same reason: the two of
  // scenes/work-stretches.mjs, then scenes/copies.mjs, then
  // scenes/pricing.mjs.
  'bird-counts': { folder: 'bird-counts', stacks: ['python'] },
  'kiln-log': { folder: 'kiln-log', stacks: ['python'] },
  'recipe-box': { folder: 'recipe-box', stacks: ['web'] },
  'bike-routes': { folder: 'bike-routes', stacks: ['web'] },
  // Each holds one scene of scenes/turns-and-presence.mjs alone: a message
  // sent while Codex worked, one Claude Code queued, the time spent reading
  // a reply, runs a program started.
  'ferry-times': { folder: 'ferry-times', stacks: ['python'] },
  'seed-library': { folder: 'seed-library', stacks: ['python'] },
  'puzzle-hunt': { folder: 'puzzle-hunt', stacks: ['python'] },
  'nightly-reports': { folder: 'nightly-reports', stacks: ['ops'] },
  // The folders the Cowork sessions of scenes/cowork.mjs picked: a git
  // repository another tool works in, and a folder that is no repository.
  'quilt-shop': {
    folder: 'quilt-shop',
    stacks: ['web'],
    repository: {
      branch: 'main',
      remotes: [
        { name: 'origin', url: 'https://git.example.com/lin/quilt-shop.git' },
      ],
      subfolders: ['docs'],
    },
  },
  'fabric-swatches': {
    folder: 'fabric-swatches',
    base: 'Documents',
    stacks: [],
  },
  // Each holds one scene of scenes/subagent-time.mjs alone: subagents sent
  // at once, one that stopped without settling, a Codex subagent that
  // outlives its parent's task.
  'bee-hives': { folder: 'bee-hives', stacks: ['python'] },
  'star-charts': { folder: 'star-charts', stacks: ['python'] },
  'choir-scores': { folder: 'choir-scores', stacks: ['python'] },
}

/** The projects each tool's background conversations are spread over. */
export const TOOL_PROJECTS = {
  'claude-code': ['pathkeep', 'pathkeep-search', 'notes-site', 'ledger'],
  codex: ['pathkeep', 'pathkeep-search', 'tidepool', 'infra-scripts'],
  pi: ['pathkeep', 'notes-site', 'infra-scripts'],
  deepseek: ['tidepool', 'ledger'],
}

export const projectFolder = (home, project) =>
  path.join(home, PROJECTS[project].base ?? 'code', PROJECTS[project].folder)

/** `.git` of a repository: `HEAD` on `branch`, and `config` with its remotes. */
function writeRepository(write, gitDir, branch, remotes) {
  mkdirSync(path.join(gitDir, 'refs', 'heads'), { recursive: true })
  mkdirSync(path.join(gitDir, 'objects'), { recursive: true })
  write(path.join(gitDir, 'HEAD'), `ref: refs/heads/${branch}\n`)
  write(
    path.join(gitDir, 'config'),
    '[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n' +
      remotes
        .map(
          ({ name, url }) =>
            `[remote "${name}"]\n\turl = ${url}\n\tfetch = +refs/heads/*:refs/remotes/${name}/*\n`,
        )
        .join('') +
      `[branch "${branch}"]\n\tremote = origin\n\tmerge = refs/heads/${branch}\n`,
  )
}

export function writeProjects(ctx) {
  for (const [key, project] of Object.entries(PROJECTS))
    if (!project.gone)
      mkdirSync(projectFolder(ctx.home, key), { recursive: true })
  const repository = projectFolder(ctx.home, 'pathkeep')
  const worktree = projectFolder(ctx.home, 'pathkeep-search')
  const gitDir = path.join(repository, '.git')
  const admin = path.join(gitDir, 'worktrees', 'pathkeep-search')
  const remotes = [
    { name: 'origin', url: 'https://git.example.com/lin/pathkeep.git' },
    { name: 'mirror', url: 'git@git.example.com:lin/pathkeep-mirror.git' },
  ]
  // Dated with the oldest conversations, like everything else the fixture writes.
  const cloned = dayAt(ctx.today, DAYS, 9, 0)
  const write = (file, text) => {
    mkdirSync(path.dirname(file), { recursive: true })
    writeFileSync(file, text)
    utimesSync(file, cloned / 1000, cloned / 1000)
  }
  writeRepository(write, gitDir, 'main', remotes)
  write(path.join(admin, 'HEAD'), 'ref: refs/heads/search-ranking\n')
  write(path.join(admin, 'commondir'), '../..\n')
  write(path.join(admin, 'gitdir'), `${path.join(worktree, '.git')}\n`)
  write(path.join(worktree, '.git'), `gitdir: ${admin}\n`)
  const others = {}
  for (const [key, project] of Object.entries(PROJECTS)) {
    if (!project.repository) continue
    const folder = projectFolder(ctx.home, key)
    const own = path.join(folder, '.git')
    const { branch, remotes: theirs, subfolders = [] } = project.repository
    writeRepository(write, own, branch, theirs)
    for (const sub of subfolders)
      mkdirSync(path.join(folder, sub), { recursive: true })
    others[key] = {
      kind: 'repository',
      branch,
      gitDir: own,
      commonDir: own,
      remotes: theirs,
    }
  }
  return Object.entries(PROJECTS).map(([key, project]) => ({
    key,
    folder: projectFolder(ctx.home, key),
    exists: !project.gone,
    git:
      key === 'pathkeep'
        ? {
            kind: 'repository',
            branch: 'main',
            gitDir,
            commonDir: gitDir,
            remotes,
          }
        : key === 'pathkeep-search'
          ? {
              kind: 'worktree',
              branch: 'search-ranking',
              gitDir: admin,
              commonDir: gitDir,
              remotes,
            }
          : (others[key] ?? null),
  }))
}
