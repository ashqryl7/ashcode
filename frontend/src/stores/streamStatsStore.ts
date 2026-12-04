import { create } from 'zustand'

export interface SessionStreamStats {
  startedAt: number | null
  lastDeltaAt: number | null
  estimatedTokens: number
  tps: number | null
  isStreaming: boolean
}

interface StreamStatsState {
  bySession: Record<string, SessionStreamStats>
  startTurn: (sessionId: string) => void
  recordDelta: (sessionId: string, delta: string) => void
  finishTurn: (sessionId: string, exactOutputTokens?: number) => void
}

const EMPTY_STATS: SessionStreamStats = {
  startedAt: null,
  lastDeltaAt: null,
  estimatedTokens: 0,
  tps: null,
  isStreaming: false,
}

export const useStreamStatsStore = create<StreamStatsState>((set) => ({
  bySession: {},

  startTurn: (sessionId) =>
    set((state) => {
      const prev = state.bySession[sessionId]
      if (prev?.isStreaming) return state
      return {
        bySession: {
          ...state.bySession,
          [sessionId]: {
            startedAt: Date.now(),
            lastDeltaAt: null,
            estimatedTokens: 0,
            tps: prev?.tps ?? null,
            isStreaming: true,
          },
        },
      }
    }),

  recordDelta: (sessionId, delta) =>
    set((state) => {
      if (!delta) return state
      const now = Date.now()
      const prev = state.bySession[sessionId] ?? EMPTY_STATS
      const startedAt = prev.startedAt ?? now
      const estimatedTokens = prev.estimatedTokens + Math.max(0.25, delta.length / 4)
      const elapsedSec = (now - startedAt) / 1000
      const tps = elapsedSec >= 0.25 ? Math.min(999.9, estimatedTokens / elapsedSec) : prev.tps

      return {
        bySession: {
          ...state.bySession,
          [sessionId]: {
            startedAt,
            lastDeltaAt: now,
            estimatedTokens,
            tps,
            isStreaming: true,
          },
        },
      }
    }),

  finishTurn: (sessionId, exactOutputTokens) =>
    set((state) => {
      const prev = state.bySession[sessionId]
      if (!prev) return state
      const endAt = prev.lastDeltaAt ?? Date.now()
      const elapsedSec = prev.startedAt ? Math.max(0.25, (endAt - prev.startedAt) / 1000) : 0
      const tokens = exactOutputTokens && exactOutputTokens > 0 ? exactOutputTokens : prev.estimatedTokens
      const tps =
        elapsedSec > 0 && tokens > 0
          ? Math.min(999.9, tokens / elapsedSec)
          : prev.tps

      return {
        bySession: {
          ...state.bySession,
          [sessionId]: {
            ...prev,
            estimatedTokens: Math.round(tokens),
            tps,
            isStreaming: false,
          },
        },
      }
    }),
}))
