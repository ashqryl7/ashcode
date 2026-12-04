import { showToast } from '@/lib/toast'

let sharedAudioCtx: AudioContext | null = null
let permissionRequestedThisSession = false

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
 * Unlocks Web Audio on a user gesture (e.g. clicking Send) so Brave/Chrome autoplay
 * policies allow the completion chime when the response finishes later.
 */
export function unlockAudioContext(): void {
  try {
    getAudioContext()
  } catch {
    // Ignore audio context errors.
  }
}

/**
 * Requests browser (Brave/Chrome/OS) notification permission from a user gesture
 * once per session when permission is still 'default'.
 */
export function ensureBrowserNotificationPermission(): void {
  if (permissionRequestedThisSession) return
  if (typeof Notification === 'undefined') return
  if (Notification.permission !== 'default') return
  permissionRequestedThisSession = true
  try {
    void Notification.requestPermission().catch(() => {})
  } catch {
    // Ignore permission errors in restricted browsers.
  }
}

/**
 * Plays a crisp, soft three-note ascending chime (E5 -> G#5 -> B5) inspired by
 * Antigravity / OpenCode when an assistant turn finishes.
 */
export function playCompletionSound(): void {
  try {
    const ctx = getAudioContext()
    if (!ctx) return

    const now = ctx.currentTime
    const notes = [
      { freq: 659.25, start: 0, duration: 0.18, gain: 0.065 },
      { freq: 830.61, start: 0.075, duration: 0.2, gain: 0.07 },
      { freq: 987.77, start: 0.15, duration: 0.34, gain: 0.085 },
    ]

    for (const note of notes) {
      const osc = ctx.createOscillator()
      const gain = ctx.createGain()

      osc.type = 'triangle'
      osc.frequency.setValueAtTime(note.freq, now + note.start)

      gain.gain.setValueAtTime(0.0001, now + note.start)
      gain.gain.exponentialRampToValueAtTime(note.gain, now + note.start + 0.015)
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

async function sendBrowserNotification(title: string, body: string): Promise<void> {
  if (typeof Notification === 'undefined' || Notification.permission !== 'granted') return

  const options: NotificationOptions = {
    body,
    icon: '/icons/ashcode-192.png',
    badge: '/icons/badge-96x96.png',
    tag: 'ashcode-session-complete',
    silent: true,
  }

  try {
    if (typeof navigator !== 'undefined' && 'serviceWorker' in navigator) {
      const reg = await navigator.serviceWorker.getRegistration()
      if (reg) {
        await reg.showNotification(title, options)
        return
      }
    }
    new Notification(title, options)
  } catch {
    try {
      new Notification(title, options)
    } catch {
      // Ignore Notification constructor errors in restricted environments.
    }
  }
}

export function notifySessionFinished(
  sessionTitle?: string,
  options?: { force?: boolean },
): void {
  playCompletionSound()

  const body = sessionTitle
    ? `Finished in "${sessionTitle}"`
    : 'Response ready.'

  const browserNotificationsEnabled =
    typeof Notification !== 'undefined' && Notification.permission === 'granted'

  if (browserNotificationsEnabled) {
    const isAway =
      typeof document !== 'undefined' &&
      (document.visibilityState !== 'visible' || !document.hasFocus())
    if (isAway || options?.force) {
      void sendBrowserNotification('AshCode — Response ready', body)
    }
    return
  }

  showToast.success('Response ready', {
    description: body,
    duration: 4000,
  })
}
