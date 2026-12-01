import { useState } from 'react'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '@/lib/api'
import { Clock, Plus, Trash2, Power } from 'lucide-react'

export function SchedulesView() {
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const [repoId, setRepoId] = useState<number>(0)
  const [intervalMinutes, setIntervalMinutes] = useState(60)
  const [prompt, setPrompt] = useState('')

  const { data: repos = [] } = useQuery({ queryKey: ['repos'], queryFn: api.listRepos })
  const { data: schedules = [] } = useQuery({
    queryKey: ['schedules'],
    queryFn: api.listSchedules,
  })

  const createMut = useMutation({
    mutationFn: () =>
      api.createSchedule({
        repoId: repoId || repos[0]?.id || 1,
        name,
        intervalMinutes,
        prompt,
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['schedules'] })
      setName('')
      setPrompt('')
    },
  })

  const toggleMut = useMutation({
    mutationFn: api.toggleSchedule,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['schedules'] }),
  })

  const deleteMut = useMutation({
    mutationFn: api.deleteSchedule,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['schedules'] }),
  })

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-6">
      <div>
        <h1 className="text-xl font-semibold tracking-tight text-[#f4f5f7]">Schedules</h1>
        <p className="text-[13px] text-[#9aa1b0] mt-0.5">
          Automated recurring OpenCode jobs per repository.
        </p>
      </div>

      <div className="rounded-xl border border-[#232732] bg-[#111318] p-5 space-y-3">
        <h2 className="text-[14px] font-medium text-[#f4f5f7]">New Schedule</h2>
        <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Job name"
            className="rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
          />
          <select
            value={repoId || repos[0]?.id || ''}
            onChange={(e) => setRepoId(Number(e.target.value))}
            className="rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] focus:border-blue-500 focus:outline-none"
          >
            {repos.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name || r.localPath}
              </option>
            ))}
          </select>
          <input
            type="number"
            min={1}
            value={intervalMinutes}
            onChange={(e) => setIntervalMinutes(Number(e.target.value))}
            placeholder="Interval (minutes)"
            className="rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] focus:border-blue-500 focus:outline-none"
          />
        </div>
        <textarea
          rows={2}
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          placeholder="Prompt to execute on schedule..."
          className="w-full rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
        />
        <div className="flex justify-end">
          <button
            onClick={() => createMut.mutate()}
            disabled={!name.trim() || !prompt.trim() || createMut.isPending}
            className="flex items-center gap-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-40 px-3.5 py-2 text-[13px] font-medium text-white"
          >
            <Plus className="w-4 h-4" />
            Create Schedule
          </button>
        </div>
      </div>

      <div className="space-y-2.5">
        {schedules.map((job) => (
          <div
            key={job.id}
            className="rounded-xl border border-[#232732] bg-[#111318] p-4 flex items-center justify-between gap-4"
          >
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <Clock className="w-4 h-4 text-blue-400 shrink-0" />
                <span className="text-[14px] font-medium text-[#f4f5f7]">{job.name}</span>
                <span
                  className={`rounded px-1.5 py-0.5 text-[11px] ${
                    job.enabled
                      ? 'bg-emerald-500/10 text-emerald-400'
                      : 'bg-[#171a21] text-[#646c7d]'
                  }`}
                >
                  {job.enabled ? 'active' : 'paused'}
                </span>
              </div>
              <p className="text-[12px] text-[#9aa1b0] mt-1 truncate">{job.prompt}</p>
            </div>

            <div className="flex items-center gap-1.5 shrink-0">
              <button
                onClick={() => toggleMut.mutate(job.id)}
                className="p-2 rounded-lg border border-[#232732] hover:bg-[#1d212a] text-[#9aa1b0] hover:text-[#f4f5f7]"
              >
                <Power className="w-4 h-4" />
              </button>
              <button
                onClick={() => deleteMut.mutate(job.id)}
                className="p-2 rounded-lg border border-[#232732] hover:bg-red-500/10 text-[#9aa1b0] hover:text-red-400"
              >
                <Trash2 className="w-4 h-4" />
              </button>
            </div>
          </div>
        ))}
      </div>
    </div>
  )
}
