import { showToast } from '@/lib/toast'

let sharedAudioCtx: AudioContext | null = null

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null
  const AudioCtx =
    window.AudioContext ??
    (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext
  if (!AudioCtx) return null
  if (!sharedAudioCtx) {
    sharedAudioCtx = new AudioCtx()
  }
  if (sharedAudioCtx.state === 'suspended') {
    void sharedAudioCtx.resume().catch(() => {})
  }
  return sharedAudioCtx
}

/**
 * Plays a soft two-note ascending chime (E5 -> B5) inspired by Antigravity / OpenCode
 * when an assistant turn finishes.
 */
export function playCompletionSound(): void {
  try {
    const ctx = getAudioContext()
    if (!ctx) return

    const now = ctx.currentTime
    const notes = [
      { freq: 659.25, start: 0, duration: 0.22, gain: 0.08 },
      { freq: 987.77, start: 0.09, duration: 0.34, gain: 0.09 },
    ]

    for (const note of notes) {
      const osc = ctx.createOscillator()
      const gain = ctx.createGain()

      osc.type = 'sine'
      osc.frequency.setValueAtTime(note.freq, now + note.start)

      gain.gain.setValueAtTime(0.0001, now + note.start)
      gain.gain.exponentialRampToValueAtTime(note.gain, now + note.start + 0.018)
      gain.gain.exponentialRampToValueAtTime(0.0001, now + note.start + note.duration)

      osc.connect(gain)
      gain.connect(ctx.destination)

      osc.start(now + note.start)
      osc.stop(now + note.start + note.duration + 0.02)
    }
  } catch {
    // Ignore audio context errors when autoplay is blocked by the browser.
  }
}

export function notifySessionFinished(sessionTitle?: string): void {
  playCompletionSound()

  const body = sessionTitle
    ? `Finished in "${sessionTitle}"`
    : 'Response ready.'

  showToast.success('Response ready', {
    description: body,
    duration: 4000,
  })

  if (
    typeof document !== 'undefined' &&
    document.visibilityState !== 'visible' &&
    typeof Notification !== 'undefined' &&
    Notification.permission === 'granted'
  ) {
    try {
      new Notification('AshCode — Response ready', {
        body,
        icon: '/icons/ashcode-192.png',
        tag: 'ashcode-session-complete',
      })
    } catch {
      // Ignore Notification constructor errors in restricted environments.
    }
  }
}
