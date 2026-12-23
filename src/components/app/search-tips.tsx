/**
 * A search box's cheat sheet: a "?" button that opens (on click, focus +
 * Enter, or a short hover) a list of what the box understands, each with an
 * example that is searched when picked.
 *
 * Responsible for: the button, the sheet and how it opens. Not responsible
 * for: the examples and their wording, which each search has of its own.
 */
import { CircleHelp } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from '@/components/ui/popover'

const HOVER_OPEN_MS = 350
const HOVER_CLOSE_MS = 200

export interface SearchTip {
  /** Worked out when the sheet opens, for dates near today. */
  query: string | (() => string)
  help: string
}

export function SearchTips({
  label,
  title,
  intro,
  footer,
  tips,
  align = 'end',
  onPick,
}: {
  label: string
  title: string
  intro: string
  footer: string
  tips: readonly SearchTip[]
  /** The side of the button the sheet lines up with. */
  align?: 'start' | 'end'
  onPick: (query: string) => void
}) {
  const [open, setOpen] = useState(false)
  // Opened by click or keyboard: stays until dismissed, hover does not close it.
  const pinned = useRef(false)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])

  const hoverOpen = () => {
    clearTimeout(timer.current)
    if (!open) timer.current = setTimeout(() => setOpen(true), HOVER_OPEN_MS)
  }
  const hoverClose = () => {
    clearTimeout(timer.current)
    if (!pinned.current)
      timer.current = setTimeout(() => setOpen(false), HOVER_CLOSE_MS)
  }

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        clearTimeout(timer.current)
        pinned.current = next
        setOpen(next)
      }}
    >
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={label}
          onPointerEnter={hoverOpen}
          onPointerLeave={hoverClose}
          className="flex size-[22px] items-center justify-center rounded-full text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 data-[state=open]:text-foreground"
        >
          <CircleHelp className="size-4" />
        </button>
      </PopoverTrigger>
      <PopoverContent
        align={align}
        sideOffset={10}
        onPointerEnter={() => clearTimeout(timer.current)}
        onPointerLeave={hoverClose}
        // Keep focus in the search box when the sheet opens on hover.
        onOpenAutoFocus={(event) => {
          if (!pinned.current) event.preventDefault()
        }}
        className="w-[380px] p-0"
      >
        <div className="flex flex-col gap-0.5 border-b px-4 pt-3.5 pb-3">
          <h2 className="text-sm font-semibold">{title}</h2>
          <p className="text-xs text-muted-foreground">{intro}</p>
        </div>
        <ul className="flex max-h-[min(420px,60vh)] flex-col overflow-y-auto p-1.5">
          {tips.map(({ query, help }) => {
            const text = typeof query === 'function' ? query() : query
            return (
              <li key={help}>
                <button
                  type="button"
                  onClick={() => {
                    pinned.current = false
                    setOpen(false)
                    onPick(text)
                  }}
                  className="flex w-full flex-col gap-0.5 rounded-md px-2.5 py-1.5 text-left outline-none hover:bg-muted focus-visible:bg-muted focus-visible:ring-2 focus-visible:ring-ring/50"
                >
                  <code className="font-mono text-[12px] text-foreground">
                    {text}
                  </code>
                  <span className="text-xs text-muted-foreground">{help}</span>
                </button>
              </li>
            )
          })}
        </ul>
        <p className="border-t px-4 py-2.5 text-[11px] leading-relaxed text-muted-foreground">
          {footer}
        </p>
      </PopoverContent>
    </Popover>
  )
}
