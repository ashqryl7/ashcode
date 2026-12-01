import { useEffect, useState } from 'react'
import { useQuery, useMutation } from '@tanstack/react-query'
import { api } from '@/lib/api'
import { Save, Cpu, FileText, Settings2 } from 'lucide-react'

export function SettingsView() {
  const [configText, setConfigText] = useState('')
  const [agentsMd, setAgentsMd] = useState('')
  const [savedNotice, setSavedNotice] = useState<string | null>(null)

  const { data: health } = useQuery({ queryKey: ['health'], queryFn: api.getHealth })
  const { data: providers } = useQuery({ queryKey: ['providers'], queryFn: api.listProviders })
  const { data: ocConfig } = useQuery({
    queryKey: ['opencode-config'],
    queryFn: api.getOpenCodeConfig,
  })
  const { data: agentsData } = useQuery({ queryKey: ['agents-md'], queryFn: api.getAgentsMd })

  useEffect(() => {
    if (ocConfig) setConfigText(JSON.stringify(ocConfig.config, null, 2))
  }, [ocConfig])

  useEffect(() => {
    if (agentsData) setAgentsMd(agentsData.content)
  }, [agentsData])

  const saveConfigMut = useMutation({
    mutationFn: () => api.updateOpenCodeConfig(JSON.parse(configText)),
    onSuccess: () => {
      setSavedNotice('Saved opencode.json')
      setTimeout(() => setSavedNotice(null), 2500)
    },
  })

  const saveAgentsMut = useMutation({
    mutationFn: () => api.updateAgentsMd(agentsMd),
    onSuccess: () => {
      setSavedNotice('Saved AGENTS.md')
      setTimeout(() => setSavedNotice(null), 2500)
    },
  })

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-6">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#f4f5f7]">Settings</h1>
          <p className="text-[13px] text-[#9aa1b0] mt-0.5">
            Runtime status, OpenCode configuration, and global agent instructions.
          </p>
        </div>
        {savedNotice && (
          <span className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-1.5 text-[12px] text-emerald-400">
            {savedNotice}
          </span>
        )}
      </div>

      {/* System Status */}
      <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
        <div className="rounded-xl border border-[#232732] bg-[#111318] p-4">
          <div className="flex items-center gap-2 text-[12px] text-[#9aa1b0] mb-1">
            <Cpu className="w-3.5 h-3.5 text-blue-400" />
            Backend Runtime
          </div>
          <div className="text-[16px] font-semibold text-[#f4f5f7]">
            Rust ({health?.opencodeManagerVersion ?? '2.0.0'})
          </div>
        </div>
        <div className="rounded-xl border border-[#232732] bg-[#111318] p-4">
          <div className="text-[12px] text-[#9aa1b0] mb-1">OpenCode Server</div>
          <div className="text-[16px] font-semibold text-emerald-400">
            {health?.opencode ?? 'checking'} (:{health?.opencodePort ?? 5551})
          </div>
        </div>
        <div className="rounded-xl border border-[#232732] bg-[#111318] p-4">
          <div className="text-[12px] text-[#9aa1b0] mb-1">OpenCode CLI Version</div>
          <div className="text-[16px] font-semibold text-[#f4f5f7]">
            {health?.opencodeVersion ?? 'unknown'}
          </div>
        </div>
      </div>

      {/* opencode.json */}
      <div className="rounded-xl border border-[#232732] bg-[#111318] p-5 space-y-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Settings2 className="w-4 h-4 text-blue-400" />
            <h2 className="text-[14px] font-medium text-[#f4f5f7]">opencode.json</h2>
          </div>
          <button
            onClick={() => saveConfigMut.mutate()}
            className="flex items-center gap-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-[12px] font-medium text-white"
          >
            <Save className="w-3.5 h-3.5" />
            Save Config
          </button>
        </div>
        <textarea
          rows={10}
          value={configText}
          onChange={(e) => setConfigText(e.target.value)}
          spellCheck={false}
          className="w-full rounded-lg border border-[#232732] bg-[#0a0b0e] p-3 font-mono text-[12px] text-[#f4f5f7] focus:border-blue-500 focus:outline-none"
        />
      </div>

      {/* AGENTS.md */}
      <div className="rounded-xl border border-[#232732] bg-[#111318] p-5 space-y-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <FileText className="w-4 h-4 text-blue-400" />
            <h2 className="text-[14px] font-medium text-[#f4f5f7]">Global AGENTS.md</h2>
          </div>
          <button
            onClick={() => saveAgentsMut.mutate()}
            className="flex items-center gap-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-[12px] font-medium text-white"
          >
            <Save className="w-3.5 h-3.5" />
            Save AGENTS.md
          </button>
        </div>
        <textarea
          rows={8}
          value={agentsMd}
          onChange={(e) => setAgentsMd(e.target.value)}
          spellCheck={false}
          className="w-full rounded-lg border border-[#232732] bg-[#0a0b0e] p-3 font-mono text-[12px] text-[#f4f5f7] focus:border-blue-500 focus:outline-none"
        />
      </div>

      {providers && (
        <div className="rounded-xl border border-[#232732] bg-[#111318] p-5">
          <h2 className="text-[14px] font-medium text-[#f4f5f7] mb-2">Providers Snapshot</h2>
          <pre className="max-h-56 overflow-auto rounded-lg border border-[#232732] bg-[#0a0b0e] p-3 font-mono text-[11px] text-[#9aa1b0]">
            {JSON.stringify(providers, null, 2)}
          </pre>
        </div>
      )}
    </div>
  )
}
