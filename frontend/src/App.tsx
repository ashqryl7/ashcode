import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { api, AuthUser, RepoRecord } from '@/lib/api'
import { LoginView } from '@/components/LoginView'
import { ReposView } from '@/components/ReposView'
import { WorkspaceView } from '@/components/WorkspaceView'
import { SchedulesView } from '@/components/SchedulesView'
import { SettingsView } from '@/components/SettingsView'
import {
  FolderGit2,
  Clock,
  Settings,
  LogOut,
  Terminal,
  Activity,
} from 'lucide-react'

type NavTab = 'repos' | 'workspace' | 'schedules' | 'settings'

export function App() {
  const qc = useQueryClient()
  const [tab, setTab] = useState<NavTab>('repos')
  const [activeRepo, setActiveRepo] = useState<RepoRecord | null>(null)

  const { data: sessionData, isLoading: sessionLoading } = useQuery({
    queryKey: ['session'],
    queryFn: api.getSession,
    retry: false,
  })

  const { data: authConfig } = useQuery({
    queryKey: ['auth-config'],
    queryFn: api.getAuthConfig,
  })

  const { data: health } = useQuery({
    queryKey: ['health'],
    queryFn: api.getHealth,
    refetchInterval: 15000,
  })

  if (sessionLoading) {
    return (
      <div className="h-screen flex items-center justify-center bg-[#0a0b0e] text-[13px] text-[#9aa1b0]">
        Connecting to OpenCode Manager...
      </div>
    )
  }

  const user: AuthUser | null = sessionData?.user ?? null

  if (!user) {
    return (
      <LoginView
        registrationEnabled={authConfig?.registrationEnabled ?? false}
        onSuccess={() => qc.invalidateQueries({ queryKey: ['session'] })}
      />
    )
  }

  async function handleSignOut() {
    await api.signOut()
    qc.invalidateQueries({ queryKey: ['session'] })
  }

  return (
    <div className="h-screen flex bg-[#0a0b0e] text-[#f4f5f7] overflow-hidden">
      {/* Navigation Rail */}
      <aside className="w-56 shrink-0 border-r border-[#232732] bg-[#111318] flex flex-col justify-between">
        <div>
          <div className="h-12 px-4 border-b border-[#232732] flex items-center gap-2.5">
            <div className="h-7 w-7 rounded-lg bg-blue-500/10 border border-blue-500/25 flex items-center justify-center text-blue-400">
              <Terminal className="w-3.5 h-3.5" />
            </div>
            <span className="text-[13px] font-semibold tracking-tight">OpenCode</span>
          </div>

          <nav className="p-2.5 space-y-1">
            <NavItem
              icon={<FolderGit2 className="w-4 h-4" />}
              label="Repositories"
              active={tab === 'repos'}
              onClick={() => setTab('repos')}
            />
            {activeRepo && (
              <NavItem
                icon={<Terminal className="w-4 h-4" />}
                label={activeRepo.name || 'Workspace'}
                active={tab === 'workspace'}
                onClick={() => setTab('workspace')}
              />
            )}
            <NavItem
              icon={<Clock className="w-4 h-4" />}
              label="Schedules"
              active={tab === 'schedules'}
              onClick={() => setTab('schedules')}
            />
            <NavItem
              icon={<Settings className="w-4 h-4" />}
              label="Settings"
              active={tab === 'settings'}
              onClick={() => setTab('settings')}
            />
          </nav>
        </div>

        <div className="p-3 border-t border-[#232732] space-y-2.5">
          <div className="flex items-center justify-between rounded-lg border border-[#232732] bg-[#0a0b0e] px-2.5 py-2 text-[11px]">
            <span className="flex items-center gap-1.5 text-[#9aa1b0]">
              <Activity className="w-3.5 h-3.5 text-emerald-400" />
              OpenCode
            </span>
            <span
              className={
                health?.opencode === 'healthy' ? 'text-emerald-400' : 'text-amber-400'
              }
            >
              {health?.opencode ?? 'checking'}
            </span>
          </div>

          <div className="flex items-center justify-between px-1">
            <div className="min-w-0">
              <p className="text-[12px] font-medium text-[#f4f5f7] truncate">{user.name}</p>
              <p className="text-[11px] text-[#646c7d] truncate">{user.email}</p>
            </div>
            <button
              onClick={handleSignOut}
              title="Sign out"
              className="p-1.5 rounded-md text-[#9aa1b0] hover:text-[#f4f5f7] hover:bg-[#1d212a]"
            >
              <LogOut className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 min-w-0 overflow-y-auto">
        {tab === 'repos' && (
          <ReposView
            onOpenRepo={(repo) => {
              setActiveRepo(repo)
              setTab('workspace')
            }}
          />
        )}
        {tab === 'workspace' && activeRepo && (
          <WorkspaceView repo={activeRepo} onBack={() => setTab('repos')} />
        )}
        {tab === 'schedules' && <SchedulesView />}
        {tab === 'settings' && <SettingsView />}
      </main>
    </div>
  )
}

function NavItem({
  icon,
  label,
  active,
  onClick,
}: {
  icon: React.ReactNode
  label: string
  active: boolean
  onClick: () => void
}) {
  return (
    <button
      onClick={onClick}
      className={`w-full flex items-center gap-2.5 rounded-lg px-3 py-2 text-[13px] font-medium transition ${
        active
          ? 'bg-[#1d212a] text-[#f4f5f7]'
          : 'text-[#9aa1b0] hover:bg-[#171a21] hover:text-[#f4f5f7]'
      }`}
    >
      {icon}
      <span className="truncate">{label}</span>
    </button>
  )
}
