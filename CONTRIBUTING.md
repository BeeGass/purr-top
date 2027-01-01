# Contributing

Start from `dev`. Open a focused pull request against `dev` for features, fixes, and documentation. Use a [Conventional Commit](https://www.conventionalcommits.org/) title such as `fix(panel): preserve the last queue`. A PR into `dev` needs passing checks, review, and resolved review conversations.

Run the [workspace checks](docs/API_AND_VERIFICATION.md) relevant to your changes. Use the mock backend for screenshots and sample output. For a bug fix, include a test that reproduces the earlier failure.

Keep the PR up to date with its base. Both branches require **green**, **title** and **release-integrity**. The last check covers action pins, workflow syntax, package versions, release tests and source guardrails. Add every new CI job to the dependencies of `green`. Update external actions with their full commit SHA and a version comment.

PRs into both branches always run full CI. After a squash merge, GitHub automatically deletes the merged topic branch. Protected branches remain in place. The [push policy](docs/API_AND_VERIFICATION.md#when-ci-reuses-a-passing-matrix) explains how to reproduce a queue simulation and when CI repeats the full matrix.

## Promote to main

`main` receives reviewed product trees from `dev` through promotion pull requests. Keep private development files and recent run artifacts out of the published tree. The check accepts an unchanged public ancestor of `dev` or the product tree of a `dev` ancestor after excluding the development paths enforced by [the promotion script](scripts/check_promotion.sh).

Start a promotion branch at the latest `main` and use the exact reviewed `dev` tree, with only the exclusions above. This keeps a squash promotion current when the branches have different histories. Put `Promoted-Dev-Commit: <commit SHA>` on its own line in the promotion commit message. Run both checks from the promotion branch.

```sh
bash scripts/check_promotion.sh --self-test
bash scripts/check_promotion.sh --promote HEAD origin/dev
```

The **dev-ancestry** and **no-harness** checks use the policy in the base commit. GitHub checks both the proposed head and the resulting merge tree.

## Releases

1. Update both package manifests and `Cargo.lock` together. Check the version with `python3 -B scripts/release.py version`.
2. Run the **Release** workflow manually on the candidate revision. Inspect the `verified-payload` artifact for ten independent archives, `SHA256SUMS` and the release notes. A manual run never publishes, even when started on a tag.
3. Promote the verified tree to `main`. A maintainer can then push a matching `vX.Y.Z` tag. Only this tag push can publish. It rebuilds the downloads, checks their contents, rechecks the staged checksums and notes, and attests the archives before creating the GitHub release.
