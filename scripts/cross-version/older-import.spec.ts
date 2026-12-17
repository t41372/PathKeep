/**
 * A released version's own app, on an archive of its own, is given the move
 * file this version exported (CROSS_VERSION_MOVE_FILE). It must refuse the
 * file at the check, before asking for its password, and keep every visit.
 *
 * Runs in that version's checkout (run.sh copies this folder there).
 * CROSS_VERSION_EXPECT_VERSION is the version the app must report, so a
 * stale build cannot stand in for it.
 */
import { expect, test } from '@playwright/test'
import {
  attempt,
  backedUpArchive,
  bridgeUp,
  call,
  required,
  visitTotal,
} from './bridge'

test('a released version is given a later move file', async ({ request }) => {
  await bridgeUp(request)
  const info = await call<{ version: string }>(request, 'app_build_info')
  expect(info.version).toBe(required('CROSS_VERSION_EXPECT_VERSION'))
  const before = await backedUpArchive(request, 'Plaintext', null)
  const preview = await attempt(
    request,
    'preview_app_data_import',
    { bundlePath: required('CROSS_VERSION_MOVE_FILE') },
    'preview_app_data_import-later',
  )
  expect(preview.status, preview.text).not.toBe(200)
  expect(preview.text).toContain('unsupported bundle format')
  expect(await visitTotal(request, 'query_history-total-after')).toBe(before)
})
