// Rules & card-combination guide for every game, with example cards.
import { useState } from 'react'
import type { Card as CardCode } from '../generated/Card'
import { useT } from '../engine/i18n'
import { useSettings } from '../engine/settings'
import { HandRankings } from '../games/HandRankings'
import { Card } from '../ui/Card'
import { Seg, Toggle } from '../ui/common'

interface Section {
  title: string
  items: string[]
  examples?: Array<{ label: string; cards: CardCode[] }>
}

const CLIMB_ORDER: CardCode[] = ['3S', '4H', '5C', '6D', '7S', '8H', '9C', 'TD', 'JS', 'QH', 'KC', 'AD', '2S', 'LJ', 'BJ']

const RULES: Record<string, Section[]> = {
  guandan: [
    { title: '目标', items: ['四人两两对家组队，用两副牌（108 张）。', '每局按出完牌的名次升级，先打过 A 的队伍获胜。'] },
    {
      title: '牌的大小',
      items: ['2 最小，A 之上是本局的级牌，再上是小王、大王。', '红桃级牌是「逢人配」，可以当作除王以外的任何牌。'],
      examples: [{ label: '打 5 时：…K < A < 5 < 小王 < 大王；红桃 5 为万能牌', cards: ['KS', 'AS', '5S', 'LJ', 'BJ', '5H'] }],
    },
    {
      title: '牌型',
      items: ['单张、对子、三张、三带二（三张 + 一对）。', '顺子恰好 5 张；木板 = 三连对；钢板 = 两个连续的三张。', 'A 可当 1：A2345 是最小的顺子。'],
      examples: [
        { label: '三带二', cards: ['8S', '8H', '8D', '4C', '4D'] },
        { label: '顺子', cards: ['TS', 'JH', 'QC', 'KD', 'AS'] },
        { label: '木板', cards: ['5S', '5H', '6C', '6D', '7S', '7H'] },
        { label: '钢板', cards: ['9S', '9H', '9D', 'TC', 'TD', 'TS'] },
      ],
    },
    {
      title: '炸弹',
      items: ['4 张及以上同点数为炸弹，张数越多越大。', '大小：4 张 < 5 张 < 同花顺 < 6 张 < 7 张 < 8 张 < 四王。'],
      examples: [
        { label: '同花顺', cards: ['6S', '7S', '8S', '9S', 'TS'] },
        { label: '四王（天王炸）', cards: ['LJ', 'LJ', 'BJ', 'BJ'] },
      ],
    },
    {
      title: '升级与进贡',
      items: [
        '头游的队伍升级：队友二游升 3 级，三游升 2 级，末游升 1 级。',
        '下一局末游向头游进贡最大的牌（红桃级牌除外），头游还一张 10 或以下的牌；双下时两人都进贡。',
        '进贡方手里有两个大王可以抗贡。',
      ],
    },
  ],
  doudizhu: [
    { title: '目标', items: ['三人一副牌，每人 17 张，留 3 张底牌。', '叫分最高的人当地主，拿走底牌（亮给所有人）并先出；另外两人是农民，一起对抗地主。', '谁先出完谁那一方赢。'] },
    { title: '叫分', items: ['轮流叫 1、2、3 分或不叫，必须比之前的叫分高；叫到 3 分直接成为地主。', '都不叫就重新发牌。'] },
    { title: '牌的大小', items: ['3 最小，然后 4…K、A、2，小王、大王最大。'], examples: [{ label: '从小到大', cards: CLIMB_ORDER }] },
    {
      title: '牌型',
      items: ['单张、对子、三张、三带一、三带二。', '顺子至少 5 张（不含 2 和王），连对至少 3 对。', '飞机：两个以上连续的三张，可带同样数量的单牌或对子；四带二：四张同点数加两张单牌或两对（不是炸弹）。'],
      examples: [
        { label: '飞机带翅膀', cards: ['7S', '7H', '7D', '8C', '8D', '8S', '3C', '4D'] },
        { label: '四带二', cards: ['9S', '9H', '9D', '9C', '3S', '5D'] },
        { label: '炸弹', cards: ['JS', 'JH', 'JD', 'JC'] },
        { label: '王炸', cards: ['LJ', 'BJ'] },
      ],
    },
    { title: '计分', items: ['基础分 = 叫分。每出一个炸弹或王炸，分数翻倍。', '春天（农民一张没出）或反春（地主只出了第一手）再翻倍。', '地主赢得或输掉两倍分数，每个农民各一倍。'] },
  ],
  zhengshangyou: [
    { title: '目标', items: ['2–6 人各自为战，最先出完牌的人是上游，按名次计分。'] },
    { title: '牌的大小', items: ['3 最小，然后 4…K、A、2，小王、大王最大。'], examples: [{ label: '从小到大', cards: CLIMB_ORDER }] },
    {
      title: '牌型',
      items: ['单张、对子、三张、三带一 / 三带二、顺子（默认至少 5 张）、连对、飞机。', '炸弹（四张同点数）可以压任何非炸弹；王炸最大（一副牌：大王+小王；两副牌：四张王）。', '很多规则可以在开桌时调整：张数、能否带牌、2 能否进顺子等。'],
      examples: [
        { label: '顺子', cards: ['3S', '4H', '5C', '6D', '7S'] },
        { label: '连对', cards: ['5S', '5H', '6C', '6D', '7S', '7H'] },
        { label: '王炸（一副牌）', cards: ['LJ', 'BJ'] },
        { label: '王炸（两副牌）', cards: ['LJ', 'LJ', 'BJ', 'BJ'] },
      ],
    },
    { title: '出牌', items: ['跟牌必须是同样的牌型、同样的张数而且更大，或者用炸弹。', '其他人都不要时，最后出牌的人重新领出。'] },
  ],
}

export function Rules({ onBack, initial = 'guandan' }: { onBack: () => void; initial?: string }) {
  const t = useT()
  const coach = useSettings((s) => s.coach)
  const set = useSettings((s) => s.set)
  const [game, setGame] = useState(initial)
  return (
    <div className="screen">
      <div style={{ maxWidth: 820, margin: '0 auto' }} className="col">
        <div className="row">
          <button className="btn ghost" onClick={onBack}>
            ← {t('返回')}
          </button>
          <h2 style={{ fontSize: 20 }}>{t('规则与牌型')}</h2>
        </div>
        <div className="panel col" style={{ padding: 14, gap: 8 }}>
          <Toggle value={coach} onChange={(v) => set({ coach: v })} label={t('练习模式：轮到我时显示 AI 建议')} />
          <div className="muted" style={{ fontSize: 12 }}>
            {t('建议来自「普通」难度的 AI，可以一键采用；在设置里也能随时开关。')}
          </div>
        </div>
        <Seg
          value={game}
          onChange={setGame}
          options={[
            { value: 'guandan', label: t('掼蛋') },
            { value: 'doudizhu', label: t('斗地主') },
            { value: 'zhengshangyou', label: t('争上游') },
            { value: 'texas-holdem', label: t('德州扑克') },
          ]}
        />
        {game === 'texas-holdem' ? (
          <div className="panel col" style={{ padding: 18, gap: 10 }}>
            <h3>{t('流程')}</h3>
            <ul style={{ margin: 0, paddingLeft: 20, lineHeight: 1.8 }}>
              <li>{t('每人两张底牌；小盲、大盲先下注。')}</li>
              <li>{t('四轮下注：翻牌前、翻牌（3 张公共牌）、转牌、河牌（各 1 张）。')}</li>
              <li>{t('每轮可以弃牌、过牌、跟注、加注或全下；最后摊牌比大小。')}</li>
            </ul>
            <h3>{t('牌型大小')}</h3>
            <HandRankings />
          </div>
        ) : (
          RULES[game].map((sec) => (
            <div key={sec.title} className="panel col" style={{ padding: 18, gap: 8 }}>
              <h3>{t(sec.title)}</h3>
              <ul style={{ margin: 0, paddingLeft: 20, lineHeight: 1.8 }}>
                {sec.items.map((it) => (
                  <li key={it}>{t(it)}</li>
                ))}
              </ul>
              {sec.examples?.map((ex) => (
                <div key={ex.label} className="row wrap" style={{ gap: 10 }}>
                  <span className="tag">{t(ex.label)}</span>
                  <div className="mini-cards" style={{ ['--mini-w' as string]: '36px' }}>
                    {ex.cards.map((c, i) => (
                      <Card key={i} code={c} width={36} />
                    ))}
                  </div>
                </div>
              ))}
            </div>
          ))
        )}
      </div>
    </div>
  )
}
