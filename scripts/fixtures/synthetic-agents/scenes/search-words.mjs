/**
 * Responsibilities: the two conversations that pin down how Records search
 * shows what it found: a word far down a message after its characters stand
 * apart, a word four messages have where only the last has it exactly, an
 * option (`-rf`) that reads as "leave out", and a newer conversation that
 * has only the longer word.
 * Not responsible for: the languages and rules of matching themselves
 * (`agent-history/tests/`), or what the screen should show (the specs).
 */

import { dayAt } from '../basics.mjs'
import { begin, mark, word } from '../context.mjs'
import { writeClaude } from '../formats/claude-code.mjs'
import { writeCodex } from '../formats/codex.mjs'

/** 說 three times, then 230 clauses, then the word itself. */
const FAR_DOWN = `說說說${'再想一想。'.repeat(230)}話，終於說話了`

export function searchWordsScene(ctx) {
  const exact = begin(
    ctx,
    'codex-search-words',
    'codex',
    'ledger',
    dayAt(ctx.today, 45, 9, 40),
  )
  const own = word(exact, 'nightly job')
  writeCodex(exact, [
    {
      user: `Look at how the nightly job names its files${mark(exact, own)}.`,
      steps: [{ text: 'By date, then by the hour it started.' }],
    },
    { user: FAR_DOWN, steps: [{ text: '收到。' }] },
    {
      user: 'The backups from March are fine.',
      steps: [{ text: 'Both backups open.' }],
    },
    {
      user: 'Two backups are enough. Which backup is newer?',
      steps: [{ text: 'The one from Tuesday.' }],
    },
    {
      user: 'Never run rm -rf target in this folder.',
      steps: [{ text: 'Understood.' }],
    },
  ])

  const longer = begin(
    ctx,
    'claude-search-words',
    'claude-code',
    'ledger',
    dayAt(ctx.today, 44, 9, 40),
  )
  const other = word(longer, 'scheduled job')
  writeClaude(
    longer,
    [
      {
        user: `List what the scheduled job wrote${mark(longer, other)}.`,
        steps: [{ text: 'It wrote three backups.' }],
      },
    ],
    { model: 'claude-sonnet-5' },
  )
  return { exact: exact.key, longer: longer.key }
}
