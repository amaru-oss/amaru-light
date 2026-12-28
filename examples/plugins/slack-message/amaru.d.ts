/** What Amaru and a plugin give each other: plugin/wit/plugin.wit, in TypeScript. */

declare module 'amaru:plugin/types@0.1.0' {
  export interface Ticket {
    repo: string
    number: string
    title: string
    url: string
    /** The URL of its pull request, once there is one. */
    pullRequest?: string
  }

  export interface Input {
    ticket: Ticket
    /** The settings of the step, as a JSON object. */
    config: string
  }

  /** Completed with the outputs as a JSON object, or the reason it stopped. */
  export type Outcome =
    | { tag: 'completed'; val: string }
    | { tag: 'failed'; val: string }
    | { tag: 'blocked'; val: string }
}

declare module 'amaru:plugin/host@0.1.0' {
  export interface Header {
    name: string
    value: string
  }

  export interface Request {
    /** The name of the host in plugin.json. */
    host: string
    method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'
    path: string
    headers: Header[]
    body?: string
  }

  export interface Response {
    status: number
    headers: Header[]
    body: string
  }

  /** Write a line to the step's log. */
  export function log(message: string): void

  /** The time, in milliseconds since 1970. `new Date()` has no clock and stops the plugin. */
  export function now(): number

  /** Send a request. Throws when Amaru did not send it or no answer came. */
  export function fetch(request: Request): Response
}
