---
name: commit-message
description: Write or suggest a commit message. Use whenever you draft or write a commit message or jj change description, including when you suggest a message at the end of a task.
---

# Commit message

The repository's own rules come first: a commit guide in `CONTRIBUTING.md`,
`AGENTS.md` or similar, then the style of recent history (`git log` or
`jj log`). Use the rules below for whatever those leave open. If the history
doesn't use Conventional Commits, match its first-line style and apply the
rest of this guide where it still fits.

## Format

Commits follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):

```
<type>[optional scope]: <description>

[optional body]

[optional footer(s)]
```

## Description

- Imperative mood, starting with a lowercase letter, no trailing period: "add
  order cancellation", not "Added order cancellation."
- The whole first line is at most 72 characters.
- Wrap code identifiers in backticks: "fix: reject zero `Quantity` in
  `Order::new`".

## Types

- `feat`: new behavior or a change to intended behavior, such as a rule changed
  by a spec update.
- `fix`: a bug fix, where behavior didn't match what was already intended, such
  as a spec, a documented decision, or the code's clear intent.
- `refactor`: a code change without a behavior change.
- `perf`: a performance improvement without a behavior change.
- `test`: changes to tests only, including fixing or restructuring them.
- `docs`: documentation only, including `AGENTS.md` and doc comments.
- `style`: formatting only, such as a formatter run.
- `build`: the build and development setup, such as dependencies, tool
  configuration, or task runner recipes.
- `ci`: CI configuration and scripts.
- `revert`: reverting a pushed commit. The description is `revert: ` followed
  by the reverted commit's first line, which may exceed 72 characters. The body
  starts with `This reverts commit <hash>.` and gives the reason.
- `chore`: anything else outside source and tests, such as `.gitignore` or
  package metadata.

When a commit fits more than one type, pick the one that best describes its
main effect. A behavior change (`feat` or `fix`) outranks the other types.

## Scope

Optional. The area the commit touches, such as a module, crate, package, or
subsystem. Reuse scopes from recent history where they fit. Omit the scope when
the change has no single area.

## Body

Add a body when the commit is complex or needs outside context to follow:
summarize the changes and the reasons for them, and link external
documentation if needed. Give reasons that hold for the change itself, not
arguments that only helped decide on it. Leave the body out when the
description says enough. If the commit implements a specific spec rule or
documented decision, name it. Mention side effects the description doesn't
cover, such as changed output or a removed option. The body starts one blank
line below the description and, except for links and pasted output, stays
within 72 characters per line.

## Breaking changes

If a commit changes a public interface, such as an API, CLI, configuration
format, or file format, in a way existing users have to adapt to, add `!` just
before the colon and describe the break in a `BREAKING CHANGE:` footer:

```
feat(api)!: report trade prices per unit instead of per order

BREAKING CHANGE: `price` in trade responses is now the unit price.
```

## Issue references

If a commit resolves an issue, add a `Resolves: #N` footer, unless the
repository uses a different form.

## Examples

```
feat(matching): fill incoming orders at the resting order's price
fix(engine): release the unused reservation when an order is cancelled
test(settlement): cover refunds for buys filled below their limit
refactor: share error mapping between the HTTP API and CLI
build: run tests with `cargo-nextest`
docs(readme): explain how to run the tests locally
revert: build: run tests with `cargo-nextest`
```
