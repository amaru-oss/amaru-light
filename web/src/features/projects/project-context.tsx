import { createContext, use } from 'react'
import type { Info, Project } from '@/lib/api/types'

export interface ProjectData {
  project: Project
  info: Info
  owner: string
  name: string
}

export const ProjectContext = createContext<ProjectData | null>(null)

/** The project of the page around this tab. */
export function useProject(): ProjectData {
  const value = use(ProjectContext)
  if (!value) throw new Error('useProject is used outside a project page')
  return value
}
