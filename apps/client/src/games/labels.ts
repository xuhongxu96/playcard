import type { ComboKind } from '../generated/ComboKind'
import type { Level } from '../generated/Level'

// Chinese names double as i18n keys (see engine/i18n.en.ts).
export const COMBO_NAME: Record<ComboKind, string> = {
  single: '单张',
  pair: '对子',
  triple: '三张',
  tripleWithOne: '三带一',
  tripleWithPair: '三带二',
  straight: '顺子',
  pairStraight: '连对',
  tripleStraight: '飞机',
  planeWithSingles: '飞机带单',
  planeWithPairs: '飞机带对',
  fourWithTwoSingles: '四带二',
  fourWithTwoPairs: '四带两对',
  bomb: '炸弹',
  straightFlush: '同花顺',
  jokerBomb: '王炸',
}

export const GUANDAN_COMBO_NAME: Partial<Record<ComboKind, string>> = {
  pairStraight: '木板',
  tripleStraight: '钢板',
  jokerBomb: '天王炸',
}

export const LEVEL_NAME: Record<Level, string> = { easy: '简单', normal: '普通', hard: '困难', master: '大师' }

export const RANK_NAME = (r: number) => ({ 11: 'J', 12: 'Q', 13: 'K', 14: 'A', 16: '小王', 17: '大王' })[r] ?? String(r)

export const PLACE_NAME = ['上游', '二游', '三游', '末游', '五游', '六游']

export const GAME_BLURB: Record<string, { title: string; tagline: string; players: string; accent: string }> = {
  guandan: { title: '掼蛋', tagline: '两副牌 · 对家组队 · 逢人配', players: '4 人', accent: '#ff8787' },
  doudizhu: { title: '斗地主', tagline: '叫分抢地主 · 两位农民联手', players: '3 人', accent: '#ffa94d' },
  zhengshangyou: { title: '争上游', tagline: '各自为战 · 先出完者为上游', players: '2–6 人', accent: '#ffd43b' },
  'texas-holdem': { title: '德州扑克', tagline: '无限注 · 锦标赛 / 现金局', players: '2–9 人', accent: '#74c0fc' },
}
