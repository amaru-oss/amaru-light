import type { Plugin, PluginVersion } from '@/lib/api/plugin-types'
import { useApprovePlugin, useInstallOffer } from '@/lib/api/plugin-queries'
import { sameRepo, sourceText, type Listed } from '@/lib/plugins'
import { ApprovalDialog } from './approval-dialog'

/** Install, or update to, the version a marketplace offers. */
export function InstallDialog({
  listed: { repo, offer, state },
  plugin,
  onClose,
}: {
  listed: Listed
  /** The plugin as it is installed. */
  plugin: Plugin | undefined
  onClose: () => void
}) {
  const install = useInstallOffer(repo, offer)
  const { manifest } = offer
  const ours = plugin?.versions.filter((v) => sameRepo(v.source, repo))
  const update = state === 'update'
  const other = state === 'other' ? plugin?.versions[0] : undefined
  return (
    <ApprovalDialog
      title={update ? `Update ${manifest.name}` : `Install ${manifest.name}`}
      manifest={manifest}
      digest={offer.digest}
      from={`${repo}/${offer.file}`}
      before={ours?.find((v) => v.approval)}
      warning={
        other
          ? `${other.manifest.name} is installed already, from another place: ${sourceText(other.source)}. This adds a version that others made.`
          : undefined
      }
      submit={update ? 'Approve and update' : 'Approve and install'}
      onApprove={(approval) => install.mutateAsync(approval)}
      done={`Installed ${manifest.name} ${manifest.version}`}
      onClose={onClose}
    />
  )
}

/** Approve an installed version, or change what it may use. */
export function ApproveDialog({
  plugin,
  version,
  onClose,
}: {
  plugin: Plugin
  version: PluginVersion
  onClose: () => void
}) {
  const approve = useApprovePlugin(plugin.id, version.version)
  const { manifest } = version
  return (
    <ApprovalDialog
      title={version.approval ? `What ${manifest.name} may use` : `Approve ${manifest.name}`}
      manifest={manifest}
      digest={version.digest}
      from={sourceText(version.source)}
      before={version}
      submit={version.approval ? 'Save' : 'Approve'}
      onApprove={(approval) => approve.mutateAsync(approval)}
      done={`Approved ${manifest.name} ${manifest.version}`}
      onClose={onClose}
    />
  )
}
