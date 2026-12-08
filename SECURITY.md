# Security policy

## Supported versions

Amaru Light is in alpha. Security fixes go to `main` and to the latest
release only.

| Version | Supported |
| --- | --- |
| Latest release | Yes |
| `nightly` and `early-access` builds | Fixed on the next build |
| Older releases | No |

## Report a vulnerability

Do not open a public issue, discussion or pull request for a security
problem.

Report it privately through GitHub:
[Report a vulnerability](https://github.com/amaru-oss/amaru-light/security/advisories/new).
Include:

- the version (`amaru --version`) and how you run it (binary, package or
  container);
- what an attacker can do, and what they need to do it;
- steps or a proof of concept that reproduces it.

You can expect an acknowledgement within a week. We will agree on a fix and
a disclosure date with you, and credit you in the advisory unless you ask us
not to.

## Scope

Amaru Light runs coding agents on issue text it does not control, with a
GitHub token. These are in scope:

- a way for issue text, review comments or repository content to make the
  daemon act outside its rules: push to a branch it did not create, merge,
  reach another repository, or read secrets it should not;
- a way past the prompt guard that it should have caught;
- leaking tokens, secrets or stored credentials, in logs, the web page or
  the API;
- reaching the web page or API without its token, or across origins.

These are known limits, not vulnerabilities:

- Worktrees are not a sandbox. The agent and the project's checks run with
  the daemon user's permissions and environment; run the daemon in a
  container or a VM, with a bot token that can only reach the repositories
  it works on.
- An agent CLI doing what its own permission settings allow.
- The prompt guard is a classifier and can miss attacks; a single miss with
  no further impact is a bug, not a vulnerability.
