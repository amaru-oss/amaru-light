/** Reading cron expressions out in words, the way the daemon runs them: UTC,
 *  five fields (minute hour day month weekday). */

const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday']
const MONTHS = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
]
const RANGES: [number, number][] = [
  [0, 59],
  [0, 23],
  [1, 31],
  [1, 12],
  [0, 6],
]

export const SCHEDULE_HINT = 'Five fields: minute hour day month weekday'

function validField(field: string, [lo, hi]: [number, number]): boolean {
  if (field === '*') return true
  const step = /^\*\/(\d+)$/.exec(field)
  if (step) return Number(step[1]) > 0
  const inRange = (v: string) => /^\d+$/.test(v) && Number(v) >= lo && Number(v) <= hi
  return field.split(',').every((part) => {
    const [a = '', b, ...rest] = part.split('-')
    if (rest.length) return false
    return b === undefined ? inRange(a) : inRange(a) && inRange(b) && Number(a) <= Number(b)
  })
}

/** Whether the daemon can run this expression. */
export function validSchedule(expr: string): boolean {
  const fields = expr.trim().split(/\s+/)
  return fields.length === 5 && fields.every((f, i) => validField(f, RANGES[i] ?? [0, 0]))
}

const pad = (n: string) => n.padStart(2, '0')
const plain = (f: string) => /^\d+$/.test(f)

function days(field: string): string {
  if (field === '1-5') return 'on weekdays'
  if (field === '0,6' || field === '6,0') return 'on weekends'
  const names = field.split(',').map((d) => (plain(d) ? DAYS[Number(d)] : d))
  return `on ${names.join(', ')}`
}

/** The N of `*\/N` when the runs it gives are N apart all round: the daemon
 *  runs at the multiples of N, so `*\/90` minutes is minute 0 only and `*\/7`
 *  leaves a gap of 4 at the top of the hour. */
function evenStep(field: string, size: number): string | null {
  const step = /^\*\/(\d+)$/.exec(field)?.[1]
  return step && size % Number(step) === 0 ? step : null
}

/** The time part: "at 03:00", "every 15 minutes", "every hour at :30". */
function time(minute: string, hour: string): string | null {
  if (plain(minute) && plain(hour)) return `at ${pad(hour)}:${pad(minute)}`
  if (minute === '*' && hour === '*') return 'every minute'
  const step = evenStep(minute, 60)
  if (step && hour === '*') return `every ${step} minutes`
  if (plain(minute) && hour === '*') return `every hour at :${pad(minute)}`
  const hstep = evenStep(hour, 24)
  if (plain(minute) && hstep) return `every ${hstep} hours at :${pad(minute)}`
  return null
}

/** An expression in words, e.g. "Every day at 03:00 UTC"; the expression
 *  itself when it is not a common shape. */
export function describeSchedule(expr: string): string {
  if (!validSchedule(expr)) return SCHEDULE_HINT
  const [minute = '', hour = '', day = '', month = '', weekday = ''] = expr.trim().split(/\s+/)
  const at = time(minute, hour)
  if (!at) return `${expr.trim()} (UTC)`
  if (day === '*' && month === '*') {
    const daily = at.startsWith('at')
    if (weekday === '*') return daily ? `Every day ${at} UTC` : `${cap(at)} (UTC)`
    return daily ? `${cap(days(weekday))} ${at} UTC` : `${cap(at)} ${days(weekday)} (UTC)`
  }
  if (plain(day) && weekday === '*') {
    const where =
      month === '*' ? 'of every month' : plain(month) ? `of ${MONTHS[Number(month) - 1]}` : null
    if (where && at.startsWith('at')) return `Day ${day} ${where} ${at} UTC`
  }
  return `${expr.trim()} (UTC)`
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)
