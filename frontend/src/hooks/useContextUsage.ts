import { useMemo } from 'react'
import { skipToken, useQuery } from '@tanstack/react-query'
import { formatOpenCodeModelRef, findModelInfo } from '@opencode-manager/shared/opencode'
import { useProviders } from '@/hooks/useProviders'
import { sessionTranscriptQueryKey } from '@/lib/queryInvalidation'
import type { TranscriptCache } from '@/lib/session-projection'

interface ContextUsage {
  totalTokens: number
  contextLimit: number | null
  usagePercentage: number | null
  currentModel: string | null
  sessionCost: number
  totalInputTokens: number
  totalOutputTokens: number
  totalReasoningTokens: number
  totalCacheReadTokens: number
  lastMessageTps: number | null
  isLoading: boolean
}

export const useContextUsage = (sessionID: string | undefined, directory?: string): ContextUsage => {
  const transcriptQuery = useQuery<TranscriptCache>({
    queryKey: sessionTranscriptQueryKey(sessionID ?? ''),
    queryFn: skipToken,
  })
  const transcriptData = transcriptQuery.data
  const messagesLoading = transcriptQuery.isPending

  const { data: providersData } = useProviders(directory)
  const models = providersData?.models

  return useMemo(() => {
    const messages = transcriptData?.transcript.messages ?? []
    const assistantMessages = messages.filter((msg) => msg.type === 'assistant')
    let latestAssistantMessage = assistantMessages[assistantMessages.length - 1]

    const sumTokens = (msg: typeof latestAssistantMessage) => {
      if (msg?.type !== 'assistant' || !msg.tokens) return 0
      return msg.tokens.input + msg.tokens.output + msg.tokens.reasoning + msg.tokens.cache.read
    }

    if (sumTokens(latestAssistantMessage) === 0 && assistantMessages.length > 1) {
      latestAssistantMessage = assistantMessages[assistantMessages.length - 2]
    }

    const activeModel = latestAssistantMessage?.type === 'assistant' ? latestAssistantMessage.model : undefined
    const currentModel = activeModel ? formatOpenCodeModelRef(activeModel) : null

    let contextLimit: number | null = null
    if (activeModel && models) {
      const model = findModelInfo(models, { providerID: activeModel.providerID, modelID: activeModel.id })
      if (model?.limit) {
        contextLimit = model.limit.context
      }
    }

    let sessionCost = 0
    let totalInputTokens = 0
    let totalOutputTokens = 0
    let totalReasoningTokens = 0
    let totalCacheReadTokens = 0

    for (const msg of assistantMessages) {
      if (msg.type !== 'assistant') continue
      sessionCost += msg.cost ?? 0
      if (msg.tokens) {
        totalInputTokens += msg.tokens.input
        totalOutputTokens += msg.tokens.output
        totalReasoningTokens += msg.tokens.reasoning
        totalCacheReadTokens += msg.tokens.cache.read
      }
    }

    let lastMessageTps: number | null = null
    if (latestAssistantMessage?.type === 'assistant' && latestAssistantMessage.tokens) {
      const out = latestAssistantMessage.tokens.output + latestAssistantMessage.tokens.reasoning
      const completed = latestAssistantMessage.time.completed
      const created = latestAssistantMessage.time.created
      if (out > 0 && completed && completed > created) {
        lastMessageTps = Math.min(999.9, out / ((completed - created) / 1000))
      }
    }

    if (messages.length === 0) {
      return {
        totalTokens: 0,
        contextLimit,
        usagePercentage: contextLimit ? 0 : null,
        currentModel,
        sessionCost: 0,
        totalInputTokens: 0,
        totalOutputTokens: 0,
        totalReasoningTokens: 0,
        totalCacheReadTokens: 0,
        lastMessageTps: null,
        isLoading: messagesLoading,
      }
    }

    const totalTokens = sumTokens(latestAssistantMessage)
    const usagePercentage = contextLimit ? (totalTokens / contextLimit) * 100 : null

    return {
      totalTokens,
      contextLimit,
      usagePercentage,
      currentModel,
      sessionCost,
      totalInputTokens,
      totalOutputTokens,
      totalReasoningTokens,
      totalCacheReadTokens,
      lastMessageTps,
      isLoading: false,
    }
  }, [transcriptData, messagesLoading, models])
}
