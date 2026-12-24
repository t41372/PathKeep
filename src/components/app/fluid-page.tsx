/**
 * The page column: it starts next to the rail and grows with the window
 * instead of sitting in a fixed centred column, so a wide window gets more
 * columns, not wide margins (`data-spaces-tradeoff.md` §4.5). Grids inside
 * decide how many columns fit, from the width this column has
 * (`@min-[…]/page:`); reading text keeps its own line length.
 */
import type { ReactNode, Ref } from 'react'
import { TitleBarStrip } from './title-bar'

export function FluidPage({
  children,
  scrollRef,
}: {
  children: ReactNode
  /** The box that scrolls, for lists that draw only the rows on screen. */
  scrollRef?: Ref<HTMLDivElement>
}) {
  return (
    <div ref={scrollRef} className="min-w-0 flex-1 overflow-y-auto">
      <TitleBarStrip />
      <div className="@container/page flex w-full flex-col gap-5 px-8 pt-9 pb-12 min-[1800px]:px-12">
        {children}
      </div>
    </div>
  )
}
