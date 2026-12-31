---
name: provider-apis
description: "GitHub, GitLab and Bitbucket in Asya for Git: browser-only sign-in, what each service needs, capabilities, throttling, fixtures. Read before any call to a service or a change to sign-in."
---

# The services

Plain Git (commit, branch, push, pull) is the same everywhere. What differs is sign-in, the list of repositories, publishing, forks,
pull requests and CI state. Each service is a client behind one interface.

## Sign-in (the owner's rule, 2026-12-31)
- Only in the system's browser, for all three. Nobody ever types or pastes a token, app password or key; there is no such field.
- One sign-in serves the API and Git over HTTPS (through our credential helper). SSH remotes use the user's own SSH setup.
- Tokens live in the system's credential store, are renewed quietly where the service allows it, and go only to their own host.
- Smallest scopes that work; what each is for is written down in ARCHITECTURE.
- A remote at any other host uses the user's own credential helper.

## To be verified before the architecture is written
Read at the service's own documentation, with the date and address noted in ARCHITECTURE:

| Service | Question |
| --- | --- |
| GitHub | device flow or loopback redirect for a public client; OAuth app or GitHub App (organisations, expiry); Enterprise Server |
| GitLab | PKCE and device flow for public clients; how a self-hosted server gets a client id |
| Bitbucket Cloud | whether a desktop app can sign in without a client secret; if not, the secret stands in the app and counts as public (the owner agreed, 2026-12-31) |

## Every call
- Paging to its end or to a stated limit; conditional requests where the service has them, for what is polled.
- Limits are normal: obey `Retry-After` and the service's own headers, back off with jitter, cap concurrency.
- Unknown fields and new values are borne. Errors say what happened and what the user can do.
- A web address of a repository is taken apart in one place: HTTPS and SSH forms, ports, nested groups at GitLab, self-hosted servers.
- Fixtures are recorded from test accounts and scrubbed before they are committed.
