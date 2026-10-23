// Hold'em hand rankings, strongest first, with example cards and how often
// each comes up with seven cards (two hole cards + five on the board).
import type { Card as CardCode } from '../generated/Card'
import { useT } from '../engine/i18n'
import { Card } from '../ui/Card'

export const RANKINGS: Array<{ name: string; desc: string; cards: CardCode[]; odds: string }> = [
  { name: '皇家同花顺', desc: '同一花色的 10 J Q K A', cards: ['AS', 'KS', 'QS', 'JS', 'TS'], odds: '0.003%' },
  { name: '同花顺', desc: '同一花色的五张连续牌', cards: ['9H', '8H', '7H', '6H', '5H'], odds: '0.03%' },
  { name: '四条', desc: '四张同点数的牌', cards: ['QC', 'QD', 'QH', 'QS', '7D'], odds: '0.17%' },
  { name: '葫芦', desc: '三条加一对，先比三条', cards: ['8S', '8H', '8D', 'KC', 'KS'], odds: '2.6%' },
  { name: '同花', desc: '五张同一花色，从大到小逐张比', cards: ['AD', 'JD', '9D', '6D', '3D'], odds: '3.0%' },
  { name: '顺子', desc: '五张连续牌，A 可作 1（A2345 最小）', cards: ['TC', '9D', '8S', '7H', '6C'], odds: '4.6%' },
  { name: '三条', desc: '三张同点数的牌', cards: ['7C', '7D', '7S', 'KH', '2D'], odds: '4.8%' },
  { name: '两对', desc: '两个对子，先比大对，再比小对，最后比单张', cards: ['JH', 'JS', '4C', '4D', 'AH'], odds: '23.5%' },
  { name: '一对', desc: '一个对子，再依次比较剩余三张', cards: ['TS', 'TD', 'KS', '8C', '4H'], odds: '43.8%' },
  { name: '高牌', desc: '以上都不是，从最大的单张比起', cards: ['AC', 'QD', '9S', '6H', '3C'], odds: '17.4%' },
]

export function HandRankings() {
  const t = useT()
  return (
    <div className="col" style={{ gap: 10 }}>
      <div className="muted" style={{ fontSize: 13 }}>
        {t('用两张底牌和五张公共牌中最好的五张比大小；牌型相同再比点数，完全相同则平分底池。')}
      </div>
      {RANKINGS.map((r, i) => (
        <div key={r.name} className="row" style={{ gap: 12, alignItems: 'center', borderBottom: '1px solid var(--panel-border)', paddingBottom: 8 }}>
          <span className="tag" style={{ minWidth: 26, textAlign: 'center' }}>
            {i + 1}
          </span>
          <div className="col grow" style={{ gap: 2 }}>
            <b>{t(r.name)}</b>
            <span className="muted" style={{ fontSize: 12 }}>
              {t(r.desc)} · {t('出现概率 {p}', { p: r.odds })}
            </span>
          </div>
          <div className="mini-cards" style={{ ['--mini-w' as string]: '30px' }}>
            {r.cards.map((c) => (
              <Card key={c} code={c} width={30} />
            ))}
          </div>
        </div>
      ))}
    </div>
  )
}
