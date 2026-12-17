/** Open History, read the conversation with the most visible records, then open Projects. */
import { check, go } from '../screens.mjs'
export default async function run({ page, clock, prepared }) {
  const { first, longest } = prepared.agent
  await clock.arm('hashchange')
  await go(page, 'agent/chats')
  await clock.finish('chat list', () =>
    check(page.locator('[data-chat-id]').first()).toHaveAttribute(
      'data-chat-id',
      first,
    ),
  )
  await clock.arm('hashchange', [
    { hash: '#/agent/chats', selector: 'main [data-part]' },
  ])
  await go(page, 'agent/chats?chat=' + encodeURIComponent(longest.id))
  await clock.finish(
    'longest conversation loaded',
    async () => {
      await check(
        page
          .locator(
            '[data-reader] [data-part*=' +
              JSON.stringify(longest.source + ':') +
              ']',
          )
          .first(),
      ).toBeVisible()
      await check(
        page.getByRole('heading', { name: longest.title, exact: true }).first(),
      ).toBeVisible()
    },
    'longest conversation first screen',
  )
  await clock.arm('hashchange')
  await go(page, 'agent/projects')
  await clock.finish('projects', () =>
    check(page.locator('[data-project-id]').first()).toHaveAttribute(
      'data-project-id',
      prepared.agent.firstProject,
    ),
  )
}
