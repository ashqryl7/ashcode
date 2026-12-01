import { useState, useEffect, useRef } from 'react'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import { api, FileNode, RepoRecord } from '@/lib/api'
import { TerminalPane } from '@/components/TerminalPane'
import {
  Folder,
  FolderOpen,
  FileCode2,
  GitBranch,
  GitCommit,
  Send,
  Square,
  Terminal as TerminalIcon,
  Plus,
  MessageSquare,
  Save,
  ArrowLeft,
  RefreshCw,
} from 'lucide-react'

interface WorkspaceViewProps {
  repo: RepoRecord
  onBack: () => void
}

export function WorkspaceView({ repo, onBack }: WorkspaceViewProps) {
  const qc = useQueryClient()
  const [leftTab, setLeftTab] = useState<'files' | 'git'>('files')
  const [centerMode, setCenterMode] = useState<'chat' | 'editor'>('chat')
  const [showTerminal, setShowTerminal] = useState(true)
  const [selectedFile, setSelectedFile] = useState<string | null>(null)
  const [editorContent, setEditorContent] = useState('')
  const [editorDirty, setEditorDirty] = useState(false)
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null)
  const [promptInput, setPromptInput] = useState('')
  const [commitMsg, setCommitMsg] = useState('')
  const chatEndRef = useRef<HTMLDivElement>(null)

  const repoTitle =
    repo.name || repo.localPath.split('/').filter(Boolean).pop() || 'Workspace'

  const { data: tree = [] } = useQuery({
    queryKey: ['tree', repo.localPath],
    queryFn: () => api.listTree(repo.localPath, 3),
  })

  const { data: gitStatus, refetch: refetchGit } = useQuery({
    queryKey: ['git-status', repo.id],
    queryFn: () => api.gitStatus(repo.id),
    refetchInterval: 8000,
  })

  const { data: sessions = [], refetch: refetchSessions } = useQuery({
    queryKey: ['opencode-sessions', repo.localPath],
    queryFn: () => api.listOpenCodeSessions(repo.localPath),
  })

  useEffect(() => {
    if (!activeSessionId && sessions.length > 0) {
      setActiveSessionId(sessions[0].id)
    }
  }, [sessions, activeSessionId])

  const { data: messages = [], refetch: refetchMessages } = useQuery({
    queryKey: ['session-messages', activeSessionId, repo.localPath],
    queryFn: () =>
      activeSessionId ? api.getSessionMessages(activeSessionId, repo.localPath) : Promise.resolve([]),
    enabled: !!activeSessionId,
    refetchInterval: 2500,
  })

  useEffect(() => {
    const es = new EventSource(
      `/api/sse/stream?directories=${encodeURIComponent(repo.localPath)}`,
      { withCredentials: true },
    )
    const onEvent = () => {
      if (activeSessionId) {
        refetchMessages()
      }
    }
    es.addEventListener('message', onEvent)
    es.addEventListener('message.updated', onEvent)
    es.addEventListener('message.part.updated', onEvent)
    es.addEventListener('session.updated', () => refetchSessions())
    return () => es.close()
  }, [repo.localPath, activeSessionId, refetchMessages, refetchSessions])

  useEffect(() => {
    chatEndRef.current?.scrollIntoView({ behavior: 'smooth' })
  }, [messages.length])

  async function openFile(path: string) {
    const res = await api.readFile(path, repo.localPath)
    setSelectedFile(path)
    setEditorContent(res.content)
    setEditorDirty(false)
    setCenterMode('editor')
  }

  const saveFileMut = useMutation({
    mutationFn: () =>
      selectedFile
        ? api.writeFile(selectedFile, editorContent, repo.localPath)
        : Promise.resolve({ success: false }),
    onSuccess: () => {
      setEditorDirty(false)
      refetchGit()
    },
  })

  const newSessionMut = useMutation({
    mutationFn: () => api.createOpenCodeSession(repo.localPath),
    onSuccess: (s) => {
      refetchSessions()
      setActiveSessionId(s.id)
      setCenterMode('chat')
    },
  })

  const sendPromptMut = useMutation({
    mutationFn: async () => {
      const text = promptInput.trim()
      if (!text) return
      let sid = activeSessionId
      if (!sid) {
        const created = await api.createOpenCodeSession(repo.localPath)
        sid = created.id
        setActiveSessionId(sid)
        await refetchSessions()
      }
      setPromptInput('')
      await api.sendSessionPrompt(sid, repo.localPath, text)
      await refetchMessages()
    },
  })

  const commitMut = useMutation({
    mutationFn: () => api.gitCommit(repo.id, commitMsg, true),
    onSuccess: () => {
      setCommitMsg('')
      refetchGit()
      qc.invalidateQueries({ queryKey: ['repos'] })
    },
  })

  return (
    <div className="h-full flex flex-col bg-[#0a0b0e]">
      {/* Top workspace bar */}
      <div className="h-11 shrink-0 border-b border-[#232732] bg-[#111318] px-4 flex items-center justify-between">
        <div className="flex items-center gap-3 min-w-0">
          <button
            onClick={onBack}
            className="p-1 rounded-md text-[#9aa1b0] hover:text-[#f4f5f7] hover:bg-[#1d212a] transition"
            title="Back to repositories"
          >
            <ArrowLeft className="w-4 h-4" />
          </button>
          <span className="text-[13px] font-semibold text-[#f4f5f7] truncate">{repoTitle}</span>
          {gitStatus?.branch && (
            <span className="inline-flex items-center gap-1 rounded-md bg-[#171a21] border border-[#232732] px-2 py-0.5 text-[11px] font-mono text-emerald-400">
              <GitBranch className="w-3 h-3" />
              {gitStatus.branch}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <div className="flex rounded-lg border border-[#232732] bg-[#0a0b0e] p-0.5 text-[12px]">
            <button
              onClick={() => setCenterMode('chat')}
              className={`px-2.5 py-1 rounded-md transition ${
                centerMode === 'chat'
                  ? 'bg-[#1d212a] text-[#f4f5f7]'
                  : 'text-[#9aa1b0] hover:text-[#f4f5f7]'
              }`}
            >
              AI Session
            </button>
            <button
              onClick={() => setCenterMode('editor')}
              className={`px-2.5 py-1 rounded-md transition ${
                centerMode === 'editor'
                  ? 'bg-[#1d212a] text-[#f4f5f7]'
                  : 'text-[#9aa1b0] hover:text-[#f4f5f7]'
              }`}
            >
              Editor
            </button>
          </div>

          <button
            onClick={() => setShowTerminal((v) => !v)}
            className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[12px] transition ${
              showTerminal
                ? 'border-blue-500/40 bg-blue-500/10 text-blue-400'
                : 'border-[#232732] bg-[#171a21] text-[#9aa1b0] hover:text-[#f4f5f7]'
            }`}
          >
            <TerminalIcon className="w-3.5 h-3.5" />
            Terminal
          </button>
        </div>
      </div>

      {/* Main split */}
      <div className="flex-1 flex min-h-0">
        {/* Left Explorer / Git */}
        <aside className="w-64 shrink-0 border-r border-[#232732] bg-[#111318] flex flex-col">
          <div className="flex border-b border-[#232732] text-[12px]">
            <button
              onClick={() => setLeftTab('files')}
              className={`flex-1 py-2 font-medium border-b-2 transition ${
                leftTab === 'files'
                  ? 'border-blue-500 text-[#f4f5f7]'
                  : 'border-transparent text-[#9aa1b0] hover:text-[#f4f5f7]'
              }`}
            >
              Files
            </button>
            <button
              onClick={() => setLeftTab('git')}
              className={`flex-1 py-2 font-medium border-b-2 transition ${
                leftTab === 'git'
                  ? 'border-blue-500 text-[#f4f5f7]'
                  : 'border-transparent text-[#9aa1b0] hover:text-[#f4f5f7]'
              }`}
            >
              Git ({gitStatus?.files.length ?? 0})
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-2">
            {leftTab === 'files' ? (
              <FileTree nodes={tree} selected={selectedFile} onSelect={openFile} />
            ) : (
              <div className="space-y-3 p-1">
                <div className="flex items-center justify-between">
                  <span className="text-[11px] uppercase tracking-wider text-[#646c7d]">
                    Changes
                  </span>
                  <button
                    onClick={() => refetchGit()}
                    className="p-1 text-[#9aa1b0] hover:text-[#f4f5f7]"
                  >
                    <RefreshCw className="w-3 h-3" />
                  </button>
                </div>

                {gitStatus?.files.length === 0 ? (
                  <p className="text-[12px] text-[#646c7d]">Working tree clean</p>
                ) : (
                  <div className="space-y-1">
                    {gitStatus?.files.map((f) => (
                      <div
                        key={f.path}
                        className="flex items-center justify-between gap-2 rounded px-2 py-1 text-[12px] font-mono bg-[#171a21]"
                      >
                        <span className="truncate text-[#f4f5f7]">{f.path}</span>
                        <span className="text-amber-400 shrink-0">{f.status}</span>
                      </div>
                    ))}
                  </div>
                )}

                <div className="pt-2 border-t border-[#232732] space-y-2">
                  <input
                    type="text"
                    value={commitMsg}
                    onChange={(e) => setCommitMsg(e.target.value)}
                    placeholder="Commit message..."
                    className="w-full rounded-md border border-[#232732] bg-[#0a0b0e] px-2.5 py-1.5 text-[12px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
                  />
                  <button
                    onClick={() => commitMut.mutate()}
                    disabled={!commitMsg.trim() || commitMut.isPending}
                    className="w-full flex items-center justify-center gap-1.5 rounded-md bg-blue-600 hover:bg-blue-500 disabled:opacity-40 py-1.5 text-[12px] font-medium text-white"
                  >
                    <GitCommit className="w-3.5 h-3.5" />
                    Commit All
                  </button>
                </div>
              </div>
            )}
          </div>
        </aside>

        {/* Center + Bottom Terminal */}
        <div className="flex-1 flex flex-col min-w-0">
          <div className="flex-1 min-h-0 flex flex-col">
            {centerMode === 'editor' ? (
              <div className="flex-1 flex flex-col min-h-0">
                <div className="h-9 shrink-0 border-b border-[#232732] bg-[#111318] px-3 flex items-center justify-between">
                  <span className="text-[12px] font-mono text-[#9aa1b0] truncate">
                    {selectedFile ?? 'Select a file from the left tree'}
                  </span>
                  {selectedFile && (
                    <button
                      onClick={() => saveFileMut.mutate()}
                      disabled={!editorDirty || saveFileMut.isPending}
                      className="flex items-center gap-1 rounded bg-blue-600 hover:bg-blue-500 disabled:opacity-40 px-2.5 py-1 text-[11px] font-medium text-white"
                    >
                      <Save className="w-3 h-3" />
                      {saveFileMut.isPending ? 'Saving...' : editorDirty ? 'Save' : 'Saved'}
                    </button>
                  )}
                </div>
                <textarea
                  value={editorContent}
                  onChange={(e) => {
                    setEditorContent(e.target.value)
                    setEditorDirty(true)
                  }}
                  spellCheck={false}
                  className="flex-1 w-full bg-[#0a0b0e] p-4 font-mono text-[13px] leading-relaxed text-[#f4f5f7] focus:outline-none resize-none"
                />
              </div>
            ) : (
              <div className="flex-1 flex min-h-0">
                {/* Session list */}
                <div className="w-52 shrink-0 border-r border-[#232732] bg-[#0e1015] flex flex-col">
                  <div className="p-2.5 border-b border-[#232732] flex items-center justify-between">
                    <span className="text-[11px] font-medium uppercase tracking-wider text-[#646c7d]">
                      Sessions
                    </span>
                    <button
                      onClick={() => newSessionMut.mutate()}
                      title="New AI session"
                      className="p-1 rounded hover:bg-[#1d212a] text-[#9aa1b0] hover:text-[#f4f5f7]"
                    >
                      <Plus className="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div className="flex-1 overflow-y-auto p-1.5 space-y-1">
                    {sessions.map((s) => (
                      <button
                        key={s.id}
                        onClick={() => setActiveSessionId(s.id)}
                        className={`w-full text-left rounded-md px-2.5 py-2 text-[12px] flex items-center gap-2 transition ${
                          activeSessionId === s.id
                            ? 'bg-[#1d212a] text-[#f4f5f7]'
                            : 'text-[#9aa1b0] hover:bg-[#171a21]'
                        }`}
                      >
                        <MessageSquare className="w-3.5 h-3.5 shrink-0 text-blue-400" />
                        <span className="truncate">{s.title || s.id.slice(0, 10)}</span>
                      </button>
                    ))}
                  </div>
                </div>

                {/* Chat stream */}
                <div className="flex-1 flex flex-col min-w-0">
                  <div className="flex-1 overflow-y-auto p-5 space-y-4">
                    {messages.length === 0 ? (
                      <div className="h-full flex flex-col items-center justify-center text-center">
                        <MessageSquare className="w-8 h-8 text-[#646c7d] mb-2" />
                        <p className="text-[14px] font-medium text-[#f4f5f7]">
                          Start an OpenCode session
                        </p>
                        <p className="text-[12px] text-[#9aa1b0] mt-1 max-w-sm">
                          Prompts stream directly through the Rust proxy to OpenCode with zero
                          buffering.
                        </p>
                      </div>
                    ) : (
                      messages.map((m) => (
                        <div
                          key={m.info.id}
                          className={`rounded-xl border px-4 py-3 text-[13px] leading-relaxed ${
                            m.info.role === 'user'
                              ? 'border-blue-500/25 bg-blue-500/5 ml-10'
                              : 'border-[#232732] bg-[#111318] mr-10'
                          }`}
                        >
                          <div className="text-[11px] font-medium uppercase tracking-wider text-[#646c7d] mb-1.5">
                            {m.info.role}
                          </div>
                          <div className="space-y-2 whitespace-pre-wrap break-words text-[#f4f5f7]">
                            {m.parts.map((part, idx) =>
                              part.type === 'text' && part.text ? (
                                <p key={idx}>{part.text}</p>
                              ) : part.type === 'tool' ? (
                                <div
                                  key={idx}
                                  className="rounded-md border border-[#232732] bg-[#0a0b0e] px-2.5 py-1.5 text-[11px] font-mono text-[#9aa1b0]"
                                >
                                  tool: {part.tool} ({part.state?.status ?? 'done'})
                                </div>
                              ) : null,
                            )}
                          </div>
                        </div>
                      ))
                    )}
                    <div ref={chatEndRef} />
                  </div>

                  {/* Prompt composer */}
                  <form
                    onSubmit={(e) => {
                      e.preventDefault()
                      sendPromptMut.mutate()
                    }}
                    className="p-3 border-t border-[#232732] bg-[#111318] flex items-end gap-2"
                  >
                    <textarea
                      rows={2}
                      value={promptInput}
                      onChange={(e) => setPromptInput(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' && !e.shiftKey) {
                          e.preventDefault()
                          sendPromptMut.mutate()
                        }
                      }}
                      placeholder="Ask OpenCode to edit, debug, or explain..."
                      className="flex-1 rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none resize-none"
                    />
                    {activeSessionId && (
                      <button
                        type="button"
                        onClick={() => api.abortSession(activeSessionId, repo.localPath)}
                        title="Abort"
                        className="p-2.5 rounded-lg border border-[#232732] bg-[#171a21] hover:bg-red-500/10 text-[#9aa1b0] hover:text-red-400 transition"
                      >
                        <Square className="w-4 h-4" />
                      </button>
                    )}
                    <button
                      type="submit"
                      disabled={!promptInput.trim() || sendPromptMut.isPending}
                      className="p-2.5 rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-40 text-white transition"
                    >
                      <Send className="w-4 h-4" />
                    </button>
                  </form>
                </div>
              </div>
            )}
          </div>

          {showTerminal && (
            <div className="h-56 shrink-0 border-t border-[#232732]">
              <TerminalPane repoId={repo.id} />
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

function FileTree({
  nodes,
  selected,
  onSelect,
  depth = 0,
}: {
  nodes: FileNode[]
  selected: string | null
  onSelect: (path: string) => void
  depth?: number
}) {
  const [openDirs, setOpenDirs] = useState<Record<string, boolean>>({})

  return (
    <div className="space-y-0.5">
      {nodes.map((node) => {
        const isOpen = !!openDirs[node.path]
        return (
          <div key={node.path}>
            <button
              onClick={() =>
                node.isDir
                  ? setOpenDirs((prev) => ({ ...prev, [node.path]: !prev[node.path] }))
                  : onSelect(node.path)
              }
              style={{ paddingLeft: `${8 + depth * 12}px` }}
              className={`w-full text-left flex items-center gap-1.5 rounded px-2 py-1 text-[12px] transition ${
                selected === node.path
                  ? 'bg-blue-500/15 text-blue-300'
                  : 'text-[#9aa1b0] hover:bg-[#171a21] hover:text-[#f4f5f7]'
              }`}
            >
              {node.isDir ? (
                isOpen ? (
                  <FolderOpen className="w-3.5 h-3.5 text-blue-400 shrink-0" />
                ) : (
                  <Folder className="w-3.5 h-3.5 text-[#646c7d] shrink-0" />
                )
              ) : (
                <FileCode2 className="w-3.5 h-3.5 text-[#646c7d] shrink-0" />
              )}
              <span className="truncate">{node.name}</span>
            </button>
            {node.isDir && isOpen && node.children && (
              <FileTree
                nodes={node.children}
                selected={selected}
                onSelect={onSelect}
                depth={depth + 1}
              />
            )}
          </div>
        )
      })}
    </div>
  )
}
