import { memo, useMemo, useState } from 'react'
import { ChevronRight, Sparkles } from 'lucide-react'

interface ReasoningPartProps {
  text: string
  isStreaming?: boolean
}

export const ReasoningPart = memo(function ReasoningPart({
  text,
  isStreaming = false,
}: ReasoningPartProps) {
  const [expanded, setExpanded] = useState(false)

  const stats = useMemo(() => {
    const trimmed = text.trim()
    const lines = trimmed.split(/\r?\n/).filter((l) => l.trim().length > 0)
    const lastLine = lines[lines.length - 1] ?? ''
    const preview =
      lastLine.length > 96 ? `${lastLine.slice(0, 96).trimEnd()}…` : lastLine
    const words = trimmed.split(/\s+/).filter(Boolean).length
    return { preview, words, lineCount: lines.length }
  }, [text])

  if (!text.trim()) return null

  return (
    <div className="my-2 rounded-xl border border-border/80 bg-card/75 backdrop-blur-sm overflow-hidden transition-[border-color,background-color] duration-150 hover:border-border">
      <button
        type="button"
        onClick={() => setExpanded((prev) => !prev)}
        aria-expanded={expanded}
        className="w-full flex items-center gap-2.5 px-3.5 py-2.5 text-left transition-colors duration-150 hover:bg-accent/50"
      >
        <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md bg-primary/10 text-primary">
          <Sparkles className={`h-3.5 w-3.5 ${isStreaming ? 'animate-pulse' : ''}`} />
        </span>

        <div className="min-w-0 flex-1 flex items-center gap-2">
          <span
            className={`text-xs font-semibold tracking-tight ${
              isStreaming ? 'shine-loading' : 'text-foreground'
            }`}
          >
            {isStreaming ? 'Thinking…' : 'Thought process'}
          </span>

          {!expanded && stats.preview && (
            <span className="hidden sm:inline truncate text-xs text-muted-foreground/80 font-normal">
              {stats.preview}
            </span>
          )}
        </div>

        <span className="shrink-0 text-[11px] font-mono text-muted-foreground/75">
          {stats.words}w
        </span>

        <ChevronRight
          className={`h-4 w-4 shrink-0 text-muted-foreground transition-transform duration-200 ease-out ${
            expanded ? 'rotate-90 text-foreground' : ''
          }`}
        />
      </button>

      <div
        className={`grid transition-[grid-template-rows,opacity] duration-200 ease-out ${
          expanded ? 'grid-rows-[1fr] opacity-100' : 'grid-rows-[0fr] opacity-0'
        }`}
      >
        <div className="overflow-hidden">
          <div className="border-t border-border/60 bg-background/40 px-4 py-3 text-xs sm:text-[13px] leading-relaxed text-muted-foreground whitespace-pre-wrap font-mono max-h-96 overflow-y-auto">
            {text.trim()}
          </div>
        </div>
      </div>
    </div>
  )
})
