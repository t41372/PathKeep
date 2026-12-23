/**
 * The order of search results: a small menu that names the order on its
 * button and says under each choice what it goes by. Orders the current
 * search can't give are listed but disabled, with a line saying why, so
 * the menu never looks broken.
 *
 * Responsible for: showing the orders and reporting the pick. Not
 * responsible for: which orders a search offers, or remembering the pick.
 */
import { ArrowDownUp, ChevronDown } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'

export interface OrderChoice<Order extends string> {
  value: Order
  name: string
  about: string
  disabled?: boolean
}

export function OrderMenu<Order extends string>({
  value,
  choices,
  label,
  note,
  onChange,
}: {
  value: Order
  choices: readonly OrderChoice<Order>[]
  /** The button's accessible name for the order it shows. */
  label: (name: string) => string
  /** Why some orders are disabled. */
  note?: string | null
  onChange: (order: Order) => void
}) {
  const name = choices.find((choice) => choice.value === value)?.name ?? ''
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          aria-label={label(name)}
          className="h-7 animate-rise gap-1.5 px-2 text-xs font-medium text-muted-foreground"
        >
          <ArrowDownUp className="size-3.5" aria-hidden />
          {name}
          <ChevronDown className="size-3.5" aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[240px]">
        <DropdownMenuRadioGroup
          value={value}
          onValueChange={(next) => onChange(next as Order)}
        >
          {choices.map((choice) => (
            <DropdownMenuRadioItem
              key={choice.value}
              value={choice.value}
              disabled={choice.disabled}
              className="items-start [&>span:first-child]:top-[9px]"
            >
              <span className="flex flex-col gap-0.5">
                <span>{choice.name}</span>
                <span className="text-xs text-muted-foreground">
                  {choice.about}
                </span>
              </span>
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        {note && (
          <p className="border-t px-2 pt-2 pb-1 text-xs leading-relaxed text-muted-foreground">
            {note}
          </p>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
