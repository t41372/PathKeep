/**
 * This version's own app makes an archive for the released versions to be
 * run on (run.sh): in CROSS_VERSION_MODE, backed up once. When
 * CROSS_VERSION_MOVE_FILE is set, it also exports the archive there as a
 * move file, for the released versions to be given.
 *
 * Writes CROSS_VERSION_OUT/made.json: this build's version, the mode, the
 * visit total History reported.
 */
import { writeFileSync } from 'node:fs'
import path from 'node:path'
import { test } from '@playwright/test'
import { backedUpArchive, bridgeUp, call, out, required } from './bridge'

const ARCHIVE_PASSWORD = 'cross-version archive password'
const MOVE_FILE_PASSWORD = 'cross-version move file password'

test('this version makes an archive for the released versions', async ({
  request,
}) => {
  await bridgeUp(request)
  const info = await call<{ version: string }>(request, 'app_build_info')
  const mode = required('CROSS_VERSION_MODE')
  if (mode !== 'Plaintext' && mode !== 'Encrypted')
    throw new Error(`CROSS_VERSION_MODE is ${mode}`)
  const total = await backedUpArchive(
    request,
    mode,
    mode === 'Encrypted' ? ARCHIVE_PASSWORD : null,
  )
  const moveFile = process.env.CROSS_VERSION_MOVE_FILE
  if (moveFile)
    await call(request, 'export_app_data', {
      targetPath: path.resolve(moveFile),
      exportPassword: MOVE_FILE_PASSWORD,
    })
  writeFileSync(
    path.join(out, 'made.json'),
    JSON.stringify({ version: info.version, mode, total }, null, 2),
  )
})
