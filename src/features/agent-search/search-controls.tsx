/**
 * The rows under the Records search box while searching: how the search
 * matches (full text or semantic) and, for full text, in which order the
 * results come; which tools' conversations, Cowork apart from Claude Code;
 * and which kinds of text it reads besides titles (`agent-history.md`
 * §3.4). Both modes take the same tools and kinds.
 *
 * Responsible for: drawing and changing those choices. Not responsible
 * for: the URL (`chats-params.ts`) or running the search.
 */
import { Sparkles } from 'lucide-react'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { OrderMenu } from '@/components/app/order-menu'
import {
  SEARCH_ORDERS,
  toggled,
  type ChatSearchMode,
} from '@/features/agent-chats/chats-params'
import { ToolIcon } from '@/features/data-kinds/tool-badge'
import { toolName } from '@/features/data-kinds/tools'
import { CHAT_TOOLS, type ChatToolId } from '@/lib/backend-client/agent-chats'
import {
  SEARCH_ROLES,
  type SearchOrder,
  type SearchRole,
} from '@/lib/backend-client/agent-search'
import { cn } from '@/lib/cn'
import { useI18n, type MessageKey } from '@/lib/i18n'
import { useChatCounts } from '@/lib/queries/agent-chats'

const roleName: Record<SearchRole, MessageKey> = {
  user: 'agentSearch.roles.user',
  agent: 'agentSearch.roles.agent',
  thinking: 'agentSearch.roles.thinking',
}

const pill =
  'h-6 rounded-md border px-2 text-[12px] transition-colors duration-150'

function Mode({
  mode,
  onMode,
}: {
  mode: ChatSearchMode
  onMode: (mode: ChatSearchMode) => void
}) {
  const { t } = useI18n()
  const item = cn(
    pill,
    'min-w-0 gap-1 font-normal text-muted-foreground shadow-none hover:bg-muted hover:text-foreground data-[state=on]:border-brand/40 data-[state=on]:bg-brand-soft data-[state=on]:text-foreground',
  )
  return (
    <ToggleGroup
      type="single"
      value={mode}
      onValueChange={(next) => next && onMode(next as ChatSearchMode)}
      spacing={1}
      aria-label={t('agentSearch.mode.label')}
    >
      <ToggleGroupItem value="text" className={item}>
        {t('agentSearch.mode.text')}
      </ToggleGroupItem>
      <ToggleGroupItem value="semantic" className={item}>
        <Sparkles className="size-3" aria-hidden />
        {t('agentSearch.mode.semantic')}
      </ToggleGroupItem>
    </ToggleGroup>
  )
}

/**
 * A change of what to search, worked out from the roles as they are when it
 * applies: the buttons may still show the roles of a click ago.
 */
export type RolesChange = (roles: SearchRole[]) => SearchRole[]

/** `roles` with `role` turned off (never the last one) or on, in order. */
function toggleRole(roles: SearchRole[], role: SearchRole) {
  if (roles.includes(role) && roles.length === 1) return roles
  return roles.includes(role)
    ? roles.filter((item) => item !== role)
    : SEARCH_ROLES.filter((item) => item === role || roles.includes(item))
}

function Roles({
  roles,
  onRoles,
}: {
  roles: SearchRole[]
  onRoles: (change: RolesChange) => void
}) {
  const { t } = useI18n()
  return (
    <div
      role="group"
      aria-label={t('agentSearch.roles.label')}
      className="flex flex-wrap items-center gap-1.5"
    >
      <span aria-hidden className="text-[11.5px] text-muted-foreground">
        {t('agentSearch.roles.label')}
      </span>
      {SEARCH_ROLES.map((role) => {
        const on = roles.includes(role)
        // At least one stays on.
        const last = on && roles.length === 1
        return (
          <button
            key={role}
            type="button"
            aria-pressed={on}
            aria-disabled={last || undefined}
            title={last ? t('agentSearch.roles.lastOne') : undefined}
            onClick={() => {
              if (last) return
              onRoles((now) => toggleRole(now, role))
            }}
            className={cn(
              pill,
              on
                ? 'border-brand/40 bg-brand-soft text-foreground'
                : 'border-dashed text-muted-foreground line-through hover:text-foreground',
            )}
          >
            {t(roleName[role])}
          </button>
        )
      })}
    </div>
  )
}

/** The order of full-text results; a regular expression has only one. */
function Order({
  order,
  regex,
  onOrder,
}: {
  order: SearchOrder
  regex: boolean
  onOrder: (order: SearchOrder) => void
}) {
  const { t } = useI18n()
  return (
    <OrderMenu
      value={regex ? 'lastActivity' : order}
      choices={SEARCH_ORDERS.map((value) => ({
        value,
        name: t(`agentSearch.order.${value}`),
        about: t(`agentSearch.order.about.${value}`),
        disabled: regex && value !== 'lastActivity',
      }))}
      label={(name) => t('agentSearch.order.label', { order: name })}
      note={regex ? t('agentSearch.order.regexNote') : null}
      onChange={onOrder}
    />
  )
}

/** A change of tools, worked out from the tools as they are when it applies. */
export type ToolsChange = (tools: ChatToolId[]) => ChatToolId[]

/**
 * One tool at a time or several; none chosen is all. Only tools with
 * conversations are offered, and the ones chosen, so a choice from a link
 * can always be undone here. With one tool there is nothing to choose.
 */
function Tools({
  tools,
  zone,
  onTools,
}: {
  tools: readonly ChatToolId[]
  zone: string
  onTools: (change: ToolsChange) => void
}) {
  const { t } = useI18n()
  const saved = useChatCounts({ timeZone: zone }).data?.tools ?? []
  const offered = CHAT_TOOLS.filter(
    (tool) => saved.includes(tool) || tools.includes(tool),
  )
  if (offered.length < 2 && tools.length === 0) return null
  const look = (on: boolean) =>
    cn(
      pill,
      'flex items-center gap-1.5 whitespace-nowrap',
      on
        ? 'border-brand/40 bg-brand-soft text-foreground'
        : 'text-muted-foreground hover:bg-muted hover:text-foreground',
    )
  return (
    <div
      role="group"
      aria-label={t('agentSearch.tools.label')}
      className="flex flex-wrap items-center gap-1.5"
    >
      <button
        type="button"
        aria-pressed={tools.length === 0}
        onClick={() => onTools(() => [])}
        className={look(tools.length === 0)}
      >
        {t('agentSearch.tools.all')}
      </button>
      {offered.map((tool) => (
        <button
          key={tool}
          type="button"
          aria-pressed={tools.includes(tool)}
          onClick={() => onTools((now) => toggled(now, tool, CHAT_TOOLS))}
          className={look(tools.includes(tool))}
        >
          <ToolIcon id={tool} />
          {t(toolName(tool))}
        </button>
      ))}
    </div>
  )
}

/** The choices and how to change them, the same for both modes. */
export interface SearchChoices {
  zone: string
  onMode: (mode: ChatSearchMode) => void
  tools: readonly ChatToolId[]
  onTools: (change: ToolsChange) => void
  roles: SearchRole[]
  onRoles: (change: RolesChange) => void
  order: SearchOrder
  /** The search is one regular expression. */
  regex: boolean
  onOrder: (order: SearchOrder) => void
}

export function SearchControls({
  mode,
  choices,
}: {
  mode: ChatSearchMode
  choices: SearchChoices
}) {
  return (
    <div className="flex flex-col gap-1.5 px-4 pt-1 pb-2">
      <div className="flex items-center justify-between gap-2">
        <Mode mode={mode} onMode={choices.onMode} />
        {mode === 'text' && (
          <Order
            order={choices.order}
            regex={choices.regex}
            onOrder={choices.onOrder}
          />
        )}
      </div>
      <Tools
        tools={choices.tools}
        zone={choices.zone}
        onTools={choices.onTools}
      />
      <Roles roles={choices.roles} onRoles={choices.onRoles} />
    </div>
  )
}
