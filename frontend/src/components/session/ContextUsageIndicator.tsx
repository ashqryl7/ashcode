import { Zap } from 'lucide-react'
import { useContextUsage } from '@/hooks/useContextUsage'
import { useStreamStatsStore } from '@/stores/streamStatsStore'

interface ContextUsageIndicatorProps {
  directory?: string
  sessionID: string | undefined
  isConnected: boolean
  isReconnecting?: boolean
}

const getUsageTextColor = (percentage: number) => {
  if (percentage < 50) return 'text-success'
  if (percentage < 80) return 'text-warning'
  return 'text-destructive'
}

const getUsageBarColor = (percentage: number) => {
  if (percentage < 50) return 'bg-success'
  if (percentage < 80) return 'bg-warning'
  return 'bg-destructive'
}

function formatCompactCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`
  if (n >= 10_000) return `${Math.round(n / 1_000)}k`
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`
  return n.toString()
}

export function ContextUsageIndicator({
  directory,
  sessionID,
  isConnected,
  isReconnecting,
}: ContextUsageIndicatorProps) {
  const {
    totalTokens,
    contextLimit,
    usagePercentage,
    sessionCost,
    totalInputTokens,
    totalOutputTokens,
    totalReasoningTokens,
    totalCacheReadTokens,
    lastMessageTps,
    isLoading,
  } = useContextUsage(sessionID, directory)

  const liveStats = useStreamStatsStore((s) => (sessionID ? s.bySession[sessionID] : undefined))

  if (isLoading) {
    return (
      <div className="flex items-center gap-2">
        <span className="text-xs text-muted-foreground">Loading...</span>
      </div>
    )
  }

  if (isReconnecting) {
    return <span className="text-xs text-warning font-medium">Reconnecting...</span>
  }

  if (!isConnected) {
    return <span className="text-xs text-muted-foreground font-medium">Disconnected</span>
  }

  const pct = Math.min(100, Math.max(0, usagePercentage ?? 0))
  const tokenText = contextLimit
    ? `${formatCompactCount(totalTokens)}/${formatCompactCount(contextLimit)} (${Math.round(pct)}%)`
    : formatCompactCount(totalTokens)

  const activeTps = liveStats?.isStreaming
    ? liveStats.tps
    : liveStats?.tps ?? lastMessageTps

  const tooltip = [
    `Context: ${totalTokens.toLocaleString()}${contextLimit ? ` / ${contextLimit.toLocaleString()} (${pct.toFixed(1)}%)` : ''}`,
    `Session In: ${totalInputTokens.toLocaleString()} • Out: ${totalOutputTokens.toLocaleString()}${totalReasoningTokens > 0 ? ` • Reasoning: ${totalReasoningTokens.toLocaleString()}` : ''}${totalCacheReadTokens > 0 ? ` • Cache: ${totalCacheReadTokens.toLocaleString()}` : ''}`,
    `Session Cost: $${sessionCost.toFixed(4)}`,
    activeTps ? `Speed: ${activeTps.toFixed(1)} tokens/s` : null,
  ]
    .filter(Boolean)
    .join('\n')

  return (
    <div
      title={tooltip}
      className="flex items-center gap-1.5 sm:gap-2 rounded-lg border border-border/70 bg-card/60 backdrop-blur-md px-2 py-1 text-[11px] tabular-nums"
    >
      <div className="flex items-center gap-1.5">
        {contextLimit ? (
          <div className="hidden md:block h-1.5 w-8 overflow-hidden rounded-full bg-muted/70">
            <div
              className={`h-full rounded-full transition-[width] duration-300 ${getUsageBarColor(pct)}`}
              style={{ width: `${Math.max(4, pct)}%` }}
            />
          </div>
        ) : null}
        <span className={`font-medium whitespace-nowrap ${getUsageTextColor(pct)}`}>
          {tokenText}
        </span>
      </div>

      {activeTps !== null && activeTps > 0 && (
        <span
          className={`hidden sm:inline-flex items-center gap-0.5 border-l border-border/60 pl-1.5 font-medium whitespace-nowrap ${
            liveStats?.isStreaming ? 'text-primary' : 'text-muted-foreground'
          }`}
        >
          <Zap className={`h-3 w-3 ${liveStats?.isStreaming ? 'animate-pulse text-primary' : ''}`} />
          {activeTps.toFixed(1)} t/s
        </span>
      )}

      {sessionCost > 0 && (
        <span className="hidden md:inline-flex items-center border-l border-border/60 pl-1.5 font-medium text-muted-foreground whitespace-nowrap">
          ${sessionCost < 0.01 ? sessionCost.toFixed(4) : sessionCost.toFixed(2)}
        </span>
      )}
    </div>
  )
}
