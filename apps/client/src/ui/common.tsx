import { AnimatePresence, motion } from 'framer-motion'
import type { ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useSession } from '../engine/store'

export function Seg<T extends string | number>({
  value,
  options,
  onChange,
  disabled,
}: {
  value: T
  options: Array<{ value: T; label: ReactNode }>
  onChange: (v: T) => void
  disabled?: boolean
}) {
  return (
    <div className="seg" role="radiogroup">
      {options.map((o) => (
        <button
          key={String(o.value)}
          className={o.value === value ? 'on' : ''}
          disabled={disabled}
          onClick={() => onChange(o.value)}
          role="radio"
          aria-checked={o.value === value}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

export function Toggle({ value, onChange, label }: { value: boolean; onChange: (v: boolean) => void; label: ReactNode }) {
  return (
    <label className="row" style={{ cursor: 'pointer', minHeight: 40 }}>
      <span
        onClick={() => onChange(!value)}
        style={{
          width: 44,
          height: 26,
          borderRadius: 13,
          background: value ? 'var(--accent)' : 'rgba(255,255,255,0.18)',
          position: 'relative',
          transition: 'background .15s',
          flex: 'none',
        }}
      >
        <span
          style={{
            position: 'absolute',
            top: 3,
            left: value ? 21 : 3,
            width: 20,
            height: 20,
            borderRadius: 10,
            background: '#fff',
            transition: 'left .15s',
          }}
        />
      </span>
      <span onClick={() => onChange(!value)}>{label}</span>
    </label>
  )
}

const AVATAR_COLORS = ['#e8590c', '#1c7ed6', '#2f9e44', '#ae3ec9', '#f08c00', '#0c8599', '#d6336c', '#5c7cfa', '#66a80f']

export function Avatar({ name, seat, turn, ring, emoji }: { name: string; seat: number; turn?: boolean; ring?: string; emoji?: string }) {
  // Bots show their level (简/普/困/大); language models show 智.
  const initial = emoji ? emoji : name.startsWith('AI·') ? name[3] : name.startsWith('大模型') ? '智' : [...(name || '?')][0]
  return (
    <div
      className={`avatar ${turn ? 'turn' : ''}`}
      style={{ background: AVATAR_COLORS[seat % AVATAR_COLORS.length], borderColor: ring ?? undefined, fontSize: emoji ? 26 : undefined }}
    >
      {initial}
    </div>
  )
}

export function Toasts() {
  const toasts = useSession((s) => s.toasts)
  return (
    <div className="toast-stack">
      <AnimatePresence>
        {toasts.map((t) => (
          <motion.div
            key={t.id}
            className={`toast ${t.kind}`}
            initial={{ opacity: 0, y: -10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0 }}
          >
            {t.text}
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  )
}

/** Rendered into <body> so it is never clipped by a positioned ancestor (e.g. the top bar). */
export function Modal({ children, onClose }: { children: ReactNode; onClose?: () => void }) {
  return createPortal(
    <motion.div
      className="overlay"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      transition={{ duration: 0.16 }}
      onClick={onClose}
    >
      <motion.div
        className="modal panel"
        initial={{ scale: 0.96, y: 8 }}
        animate={{ scale: 1, y: 0 }}
        transition={{ duration: 0.18, ease: [0.2, 0.8, 0.2, 1] }}
        onClick={(e) => e.stopPropagation()}
      >
        {children}
      </motion.div>
    </motion.div>,
    document.body,
  )
}

export function Field({ label, children, hint }: { label: ReactNode; children: ReactNode; hint?: ReactNode }) {
  return (
    <div className="col" style={{ gap: 6 }}>
      <div style={{ fontSize: 13, fontWeight: 600 }} className="muted">
        {label}
      </div>
      {children}
      {hint && (
        <div className="muted" style={{ fontSize: 12 }}>
          {hint}
        </div>
      )}
    </div>
  )
}
