/** The timeline and search-result list: `VirtualRows` plus the row renderers. */
import { useCallback, type ReactNode } from 'react'
import type { VisitItem } from './history-types'
import {
  DayHeader,
  LoadingRow,
  ResultRow,
  SessionHeader,
  VisitRow,
} from './timeline-rows'
import { ROW_HEIGHT, rowHasVisit, type TimelineRow } from './timeline-model'
import { VirtualRows } from './virtual-rows'

interface Props {
  rows: TimelineRow[]
  variant: 'timeline' | 'results'
  label: string
  selectedId: number | null
  isStarred: (url: string) => boolean
  browserName: (profileId: string) => string
  onSelect: (item: VisitItem) => void
  onOpen: (item: VisitItem) => void
  onEndReached: () => void
  scrollToIndex: number | null
  resetKey: string
  dimmed: boolean
  /** The rows belong to the previous search; the new one hasn't answered yet. */
  busy?: boolean
  /** After the last row: why the list stops there. */
  footer?: ReactNode
}

const rowKey = (row: TimelineRow) => row.key

export function VisitRows({
  rows,
  variant,
  label,
  selectedId,
  isStarred,
  browserName,
  onSelect,
  onOpen,
  onEndReached,
  scrollToIndex,
  resetKey,
  dimmed,
  busy,
  footer,
}: Props) {
  const rowHeight = useCallback(
    (row: TimelineRow) =>
      row.kind === 'visit' && variant === 'results'
        ? ROW_HEIGHT.result
        : ROW_HEIGHT[row.kind],
    [variant],
  )

  const renderRow = useCallback(
    (row: TimelineRow) => {
      switch (row.kind) {
        case 'day':
          return <DayHeader row={row} />
        case 'session':
          return <SessionHeader row={row} />
        case 'loading':
          return <LoadingRow />
        case 'visit': {
          const Row = variant === 'results' ? ResultRow : VisitRow
          return (
            <Row
              item={row.item}
              repeats={row.repeats?.length}
              selected={selectedId !== null && rowHasVisit(row, selectedId)}
              starred={isStarred(row.item.url)}
              browserName={browserName(row.item.profileId)}
              onSelect={onSelect}
              onOpen={onOpen}
            />
          )
        }
      }
    },
    [variant, selectedId, isStarred, browserName, onSelect, onOpen],
  )

  return (
    <VirtualRows
      rows={rows}
      rowKey={rowKey}
      rowHeight={rowHeight}
      renderRow={renderRow}
      label={label}
      onEndReached={onEndReached}
      scrollToIndex={scrollToIndex}
      resetKey={resetKey}
      footer={footer}
      busy={busy}
      className={
        dimmed ? 'opacity-60 transition-opacity' : 'transition-opacity'
      }
    />
  )
}
