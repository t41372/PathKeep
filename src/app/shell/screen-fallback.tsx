/**
 * What a screen shows while its code or its first answer loads: a title, a
 * row of stat cards and a large card, in the frame the pages themselves use,
 * so nothing moves when the page arrives.
 */
import { FluidPage } from '@/components/app/fluid-page'
import { Skeleton } from '@/components/ui/skeleton'

export function ScreenFallback() {
  return (
    <FluidPage>
      <Skeleton className="h-9 w-64" />
      <div className="grid grid-cols-4 gap-3">
        {Array.from({ length: 4 }, (_, index) => (
          <Skeleton key={index} className="h-24 rounded-xl" />
        ))}
      </div>
      <Skeleton className="h-64 rounded-xl" />
    </FluidPage>
  )
}
