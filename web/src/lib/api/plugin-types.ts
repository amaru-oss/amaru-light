// Plugins and marketplaces as the daemon answers (src/web/plugins.rs,
// src/web/marketplaces.rs).

import type { Field } from './workflow-types'

export interface PluginHost {
  name: string
  description: string
  /** The address the plugin suggests, or empty. */
  address: string
}

export interface PluginSecret {
  name: string
  description: string
  /** The name of the host it is sent to. */
  host: string
  required: boolean
}

/** What a plugin says about itself. */
export interface Manifest {
  api: number
  id: string
  name: string
  version: string
  description: string
  author: string
  config: Field[]
  outputs: Field[]
  hosts: PluginHost[]
  secrets: PluginSecret[]
}

/** What a version may use: addresses by host, Amaru's secrets by secret. */
export interface Approval {
  hosts: Record<string, string>
  secrets: Record<string, string>
}

export interface PluginVersion {
  version: string
  digest: string
  /** The marketplace it came from; empty for a file. */
  source: string
  size: number
  manifest: Manifest
  approval: Approval | null
  created_at: string
  /** The workflows that run this version. */
  used_by: string[]
  /** The secrets it needs that have no value. */
  missing_secrets: string[]
}

/** An installed plugin, its versions from the newest. */
export interface Plugin {
  id: string
  enabled: boolean
  versions: PluginVersion[]
  created_at: string
  updated_at: string
}

/** A plugin a marketplace offers. */
export interface Offer {
  file: string
  digest: string
  manifest: Manifest
}

/** What the index of a repository lists. */
export interface MarketplacePreview {
  repo: string
  plugins: Offer[]
  /** Why some of its plugins are left out. */
  problems: string[]
}

export interface Marketplace extends MarketplacePreview {
  default: boolean
  read_at: string | null
  /** Why the last try to read it failed. */
  error: string | null
}
