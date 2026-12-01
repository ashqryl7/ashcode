import { useState } from 'react'
import { api, AuthUser } from '@/lib/api'
import { Terminal, Lock, ArrowRight } from 'lucide-react'

interface LoginViewProps {
  registrationEnabled: boolean
  onSuccess: (user: AuthUser) => void
}

export function LoginView({ registrationEnabled, onSuccess }: LoginViewProps) {
  const [mode, setMode] = useState<'login' | 'register'>(
    registrationEnabled ? 'register' : 'login',
  )
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    setError(null)
    setLoading(true)
    try {
      const res =
        mode === 'register'
          ? await api.signUp(email, password, name || 'Admin')
          : await api.signIn(email, password)
      onSuccess(res.user)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Authentication failed')
    } finally {
      setLoading(false)
    }
  }

  return (
    <div className="min-h-screen flex items-center justify-center bg-[#0a0b0e] px-4">
      <div className="w-full max-w-[380px] rounded-xl border border-[#232732] bg-[#111318] p-7">
        <div className="flex items-center gap-2.5 mb-6">
          <div className="h-8 w-8 rounded-lg bg-blue-500/10 border border-blue-500/25 flex items-center justify-center text-blue-400">
            <Terminal className="w-4 h-4" />
          </div>
          <div>
            <h1 className="text-[15px] font-semibold tracking-tight text-[#f4f5f7]">
              OpenCode Manager
            </h1>
            <p className="text-[12px] text-[#646c7d]">Rust Control Plane</p>
          </div>
        </div>

        <h2 className="text-lg font-semibold text-[#f4f5f7] mb-1">
          {mode === 'register' ? 'Create admin account' : 'Sign in to workspace'}
        </h2>
        <p className="text-[13px] text-[#9aa1b0] mb-5">
          {mode === 'register'
            ? 'Initialize your first administrator account.'
            : 'Use your existing credentials to access the VPS.'}
        </p>

        {error && (
          <div className="mb-4 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-[13px] text-red-300">
            {error}
          </div>
        )}

        <form onSubmit={handleSubmit} className="space-y-3.5">
          {mode === 'register' && (
            <div>
              <label className="block text-[12px] font-medium text-[#9aa1b0] mb-1.5">
                Name
              </label>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Admin"
                className="w-full rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
              />
            </div>
          )}

          <div>
            <label className="block text-[12px] font-medium text-[#9aa1b0] mb-1.5">
              Email
            </label>
            <input
              type="email"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder="you@example.com"
              className="w-full rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
            />
          </div>

          <div>
            <label className="block text-[12px] font-medium text-[#9aa1b0] mb-1.5">
              Password
            </label>
            <input
              type="password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder="••••••••"
              className="w-full rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
            />
          </div>

          <button
            type="submit"
            disabled={loading}
            className="w-full mt-2 flex items-center justify-center gap-2 rounded-lg bg-blue-600 hover:bg-blue-500 active:translate-y-[0.5px] disabled:opacity-50 px-4 py-2.5 text-[13px] font-medium text-white transition"
          >
            <Lock className="w-3.5 h-3.5" />
            {loading
              ? 'Authenticating...'
              : mode === 'register'
                ? 'Create account'
                : 'Sign in'}
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </form>

        {registrationEnabled && (
          <button
            type="button"
            onClick={() => setMode(mode === 'register' ? 'login' : 'register')}
            className="mt-4 w-full text-center text-[12px] text-[#9aa1b0] hover:text-[#f4f5f7]"
          >
            {mode === 'register' ? 'Already have an account? Sign in' : 'Create initial account'}
          </button>
        )}
      </div>
    </div>
  )
}
