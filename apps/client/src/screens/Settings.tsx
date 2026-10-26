import { useT } from '../engine/i18n'
import { useState } from 'react'
import { useSettings, type CardBack as Back, type Theme } from '../engine/settings'
import { useSession } from '../engine/store'
import { isTauri, invoke } from '../engine/platform'
import { llmListModels, llmPresets } from '../engine/wasm'
import { remoteLlmListModels } from '../engine/llm'
import type { LlmProfile } from '../generated/LlmProfile'
import { Card, CardBack } from '../ui/Card'
import { Field, Seg, Toggle } from '../ui/common'

function ProfileEditor({ profile, onDone }: { profile: LlmProfile; onDone: () => void }) {
  const t = useT()
  const upsert = useSettings((s) => s.upsertProfile)
  const remove = useSettings((s) => s.removeProfile)
  const mode = useSession((s) => s.mode)
  const conn = useSession((s) => s.conn)
  const [p, setP] = useState(profile)
  const [models, setModels] = useState<string[]>([])
  const [status, setStatus] = useState('')

  const fetchModels = async () => {
    setStatus(t('获取中…'))
    try {
      const list =
        mode === 'remote' && conn
          ? await remoteLlmListModels(conn, p)
          : isTauri
            ? await invoke<string[]>('llm_list_models', { profile: p })
            : await llmListModels(p)
      setModels(list)
      setStatus(t('共 {n} 个模型', { n: list.length }))
    } catch (e) {
      setStatus(t('获取失败：{e}', { e: String(e) }))
    }
  }

  return (
    <div className="panel col" style={{ padding: 16, gap: 12 }}>
      <div className="row wrap" style={{ gap: 12 }}>
        <Field label={t('名称')}>
          <input value={p.name} onChange={(e) => setP({ ...p, name: e.target.value })} style={{ width: 160 }} />
        </Field>
        <Field label={t('接口类型')}>
          <Seg
            value={p.kind}
            onChange={(kind) => setP({ ...p, kind })}
            options={[
              { value: 'anthropic', label: 'Claude' },
              { value: 'openAiCompatible', label: t('OpenAI 兼容') },
            ]}
          />
        </Field>
      </div>
      <Field label="Base URL" hint={p.kind === 'openAiCompatible' ? t('请求发往 {Base URL}/chat/completions，例如 DeepSeek、OpenCode Go、本地 Ollama') : undefined}>
        <input value={p.baseUrl} onChange={(e) => setP({ ...p, baseUrl: e.target.value })} />
      </Field>
      <Field label="API Key" hint={isTauri ? t('保存在系统钥匙串中') : t('保存在本浏览器；联机时发送给房主用于代理请求')}>
        <input type="password" value={p.apiKey} onChange={(e) => setP({ ...p, apiKey: e.target.value })} placeholder="sk-…" />
      </Field>
      {p.kind === 'anthropic' && (
        <Field label={t('Workspace ID（可选）')} hint={t('API Key 未绑定 workspace 时需要填写')}>
          <input value={p.workspaceId ?? ''} onChange={(e) => setP({ ...p, workspaceId: e.target.value || null })} placeholder="wrkspc_…" />
        </Field>
      )}
      <Field label={t('模型')}>
        <div className="row">
          <input className="grow" list={`models-${p.id}`} value={p.model} onChange={(e) => setP({ ...p, model: e.target.value })} placeholder={t('模型 ID')} />
          <datalist id={`models-${p.id}`}>
            {models.map((m) => (
              <option key={m} value={m} />
            ))}
          </datalist>
          <button className="btn small" onClick={fetchModels}>
            {t('获取列表')}
          </button>
        </div>
      </Field>
      <Field
        label={t('推理强度')}
        hint={
          p.kind === 'anthropic'
            ? t('Claude 的 effort；低可以减少每步延迟')
            : t('发送为 reasoning_effort；OpenCode Go 留空时用 low，选「关闭」最快；其他服务商留空用默认值')
        }
      >
        <Seg
          value={p.effort ?? ''}
          onChange={(effort) => setP({ ...p, effort: effort || null })}
          options={[
            { value: '', label: t('默认') },
            ...(p.kind === 'openAiCompatible' ? [{ value: 'none', label: t('关闭') }] : []),
            { value: 'low', label: t('低') },
            { value: 'medium', label: t('中') },
            { value: 'high', label: t('高') },
          ]}
        />
      </Field>
      {status && <div className="muted" style={{ fontSize: 12 }}>{status}</div>}
      <div className="row" style={{ justifyContent: 'flex-end' }}>
        <button
          className="btn small danger"
          onClick={() => {
            remove(p.id)
            onDone()
          }}
        >
          {t('删除')}
        </button>
        <button
          className="btn small primary"
          onClick={() => {
            upsert(p)
            onDone()
          }}
        >
          {t('保存')}
        </button>
      </div>
    </div>
  )
}

const AVATARS = ['', '🐼', '🦊', '🐯', '🐸', '🐵', '🐧', '🦁', '🐨', '🐶', '🐱', '🐲']

export function Settings({ onBack }: { onBack: () => void }) {
  const t = useT()
  const s = useSettings()
  const [editing, setEditing] = useState<LlmProfile | null>(null)
  const presets = llmPresets()

  const addPreset = (id: string) => {
    const base = presets.find((p) => p.id === id)!
    const n = s.profiles.filter((p) => p.id.startsWith(id)).length
    setEditing({ ...base, id: n ? `${id}-${n + 1}` : id })
  }

  return (
    <div className="screen">
      <div style={{ maxWidth: 760, margin: '0 auto' }} className="col">
        <div className="row">
          <button className="btn ghost" onClick={onBack}>
            {t('← 返回')}
          </button>
          <h2 style={{ fontSize: 20 }}>{t('设置')}</h2>
        </div>

        <div className="panel col" style={{ padding: 18, gap: 16 }}>
          <Field label="语言 / Language">
            <Seg
              value={s.lang}
              onChange={(lang) => s.set({ lang })}
              options={[
                { value: 'zh', label: '中文' },
                { value: 'en', label: 'English' },
              ]}
            />
          </Field>
          <Field label={t('头像')}>
            <div className="row wrap" style={{ gap: 4 }}>
              {AVATARS.map((a) => (
                <button
                  key={a || 'none'}
                  className={`btn small ${s.avatar === a ? 'primary' : 'ghost'}`}
                  style={{ fontSize: a ? 20 : 13, minWidth: 40 }}
                  onClick={() => s.set({ avatar: a })}
                  aria-label={a || t('名字首字')}
                >
                  {a || t('名字首字')}
                </button>
              ))}
            </div>
          </Field>
          <Toggle value={s.coach} onChange={(coach) => s.set({ coach })} label={t('练习模式：轮到我时显示 AI 建议')} />
          <Field label={t('昵称')}>
            <input value={s.name} maxLength={24} placeholder={t('玩家')} onChange={(e) => s.set({ name: e.target.value })} />
          </Field>
          <Field label={t('主题')}>
            <Seg<Theme>
              value={s.theme}
              onChange={(theme) => s.set({ theme })}
              options={[
                { value: 'felt', label: t('经典绿呢') },
                { value: 'midnight', label: t('午夜蓝') },
                { value: 'light', label: t('清爽浅色') },
              ]}
            />
          </Field>
          <div className="row wrap" style={{ gap: 24, alignItems: 'flex-start' }}>
            <Field label={t('牌面')}>
              <Toggle value={s.fourColor} onChange={(fourColor) => s.set({ fourColor })} label={t('四色牌（♦蓝 ♣绿，更易分辨）')} />
              <div className="row" style={{ gap: 6 }}>
                {(['AS', 'KH', 'QC', '7D', 'BJ'] as const).map((c) => (
                  <Card key={c} code={c} width={52} />
                ))}
              </div>
            </Field>
            <Field label={t('牌背')}>
              <div className="row">
                {(['ruby', 'navy', 'jade'] as Back[]).map((b) => (
                  <button
                    key={b}
                    onClick={() => s.set({ cardBack: b })}
                    style={{ border: s.cardBack === b ? '2px solid var(--accent)' : '2px solid transparent', borderRadius: 10, padding: 3, background: 'none', cursor: 'pointer' }}
                  >
                    <CardBack width={46} variant={b} />
                  </button>
                ))}
              </div>
            </Field>
          </div>
          <Field label={t('AI 出牌速度')}>
            <Seg
              value={s.botSpeed}
              onChange={(botSpeed) => s.set({ botSpeed })}
              options={[
                { value: 'fast', label: t('快') },
                { value: 'normal', label: t('适中') },
                { value: 'slow', label: t('慢') },
              ]}
            />
          </Field>
          <Toggle value={s.sound} onChange={(sound) => s.set({ sound })} label={t('音效')} />
        </div>

        <div className="panel col" style={{ padding: 18, gap: 12 }}>
          <h3 style={{ fontSize: 16 }}>{t('大模型玩家')}</h3>
          <div className="muted" style={{ fontSize: 13 }}>
            {t('配置后可在开桌时把座位设为「大模型」。决策失败或超时会自动改由本地 AI 出牌。')}
          </div>
          {s.profiles.map((p) => (
            <div key={p.id} className="row" style={{ justifyContent: 'space-between', borderBottom: '1px solid var(--panel-border)', padding: '6px 0' }}>
              <div>
                <b>{p.name}</b>{' '}
                <span className="muted" style={{ fontSize: 12 }}>
                  {p.model || t('未选择模型')} · {p.apiKey ? t('已设置 Key') : t('未设置 Key')}
                </span>
              </div>
              <button className="btn small" onClick={() => setEditing(p)}>
                {t('编辑')}
              </button>
            </div>
          ))}
          {editing ? (
            <ProfileEditor key={editing.id} profile={editing} onDone={() => setEditing(null)} />
          ) : (
            <div className="row wrap">
              {presets.map((p) => (
                <button key={p.id} className="btn small" onClick={() => addPreset(p.id)}>
                  + {p.name}
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

