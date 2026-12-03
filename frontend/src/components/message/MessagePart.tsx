import { memo } from 'react'
import type { SessionMessageAssistant } from '@opencode-manager/shared/opencode'
import { TextPart } from './TextPart'
import { ToolCallPart } from './ToolCallPart'
import { ReasoningPart } from './ReasoningPart'
import { useSettings } from '@/hooks/useSettings'
import type { ShellNoticeOutcome } from '@/lib/backgroundWork'
import type { WalkthroughSource } from '@opencode-manager/shared/schemas'

type AssistantContentPart = SessionMessageAssistant['content'][number]

interface MessagePartProps {
  part: AssistantContentPart
  messageID?: string
  directory?: string
  shellOutcome?: ShellNoticeOutcome
  isStreaming?: boolean
  hasTextSibling?: boolean
  onFileClick?: (filePath: string, lineNumber?: number) => void
  onChildSessionClick?: (sessionId: string) => void
  onOpenWalkthrough?: (source?: WalkthroughSource) => void
}

export const MessagePart = memo(function MessagePart({ part, messageID, directory, shellOutcome, isStreaming = false, hasTextSibling = true, onFileClick, onChildSessionClick, onOpenWalkthrough }: MessagePartProps) {
  const { preferences } = useSettings()
  const simpleChatMode = preferences?.simpleChatMode ?? false
  const showReasoning = preferences?.showReasoning ?? true

  switch (part.type) {
    case 'text':
      return <TextPart text={part.text} isStreaming={isStreaming} onFileClick={onFileClick} />
    case 'reasoning':
      if (simpleChatMode || !showReasoning) return null
      return (
        <ReasoningPart
          text={part.text}
          isStreaming={isStreaming || !part.time?.completed}
          hasTextSibling={hasTextSibling}
        />
      )
    case 'tool':
      if (simpleChatMode && part.name !== 'subagent') return null
      return (
        <ToolCallPart
          part={part}
          messageID={messageID}
          directory={directory}
          shellOutcome={shellOutcome}
          onFileClick={onFileClick}
          onChildSessionClick={onChildSessionClick}
          onOpenWalkthrough={onOpenWalkthrough}
        />
      )
    default:
      return null
  }
})
