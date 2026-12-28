import * as amaru from 'amaru:plugin/host@0.1.0'
import type { Input, Outcome } from 'amaru:plugin/types@0.1.0'

interface Config {
  channel: string
  text?: string
}

interface Posted {
  ok: boolean
  error?: string
  ts?: string
}

/** Amaru calls this when a run comes to the step. */
export function run({ ticket, config }: Input): Outcome {
  const { channel, text } = JSON.parse(config) as Config
  const answer = amaru.fetch({
    host: 'slack',
    method: 'POST',
    path: '/api/chat.postMessage',
    headers: [
      // Amaru puts the secret in. The plugin never sees it.
      { name: 'Authorization', value: 'Bearer ${SLACK_TOKEN}' },
      { name: 'Content-Type', value: 'application/json; charset=utf-8' },
    ],
    body: JSON.stringify({ channel, text: text ?? `${ticket.title}\n${ticket.url}` }),
  })
  if (answer.status !== 200) {
    return { tag: 'failed', val: `Slack answered with status ${answer.status}` }
  }
  const posted = JSON.parse(answer.body) as Posted
  if (!posted.ok) {
    return { tag: 'blocked', val: `Slack refused the message: ${posted.error}` }
  }
  amaru.log(`posted to ${channel}`)
  return { tag: 'completed', val: JSON.stringify({ message: posted.ts }) }
}
