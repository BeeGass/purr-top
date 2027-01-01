# Contributing

Start from `dev`. Open a focused pull request against `dev` for features, fixes, and documentation. Use a [Conventional Commit](https://www.conventionalcommits.org/) title such as `fix(panel): preserve the last queue`. A PR into `dev` needs passing checks, review, and resolved review conversations.

Run the [workspace checks](docs/API_AND_VERIFICATION.md) relevant to your changes. Use the mock backend for screenshots and sample output. For a bug fix, include a test that reproduces the earlier failure.

## Promote to main

`main` receives reviewed product trees from `dev` through promotion pull requests. Keep private development files and recent run artifacts out of the published tree. The check accepts an unchanged public ancestor of `dev` or the product tree of a `dev` ancestor after excluding the development paths enforced by [the promotion script](scripts/check_promotion.sh).

When promoting an older commit, put `Promoted-Dev-Commit: <commit SHA>` on its own line in the promotion commit message. Run both checks from the promotion branch.

```sh
bash scripts/check_promotion.sh --self-test
bash scripts/check_promotion.sh --promote HEAD origin/dev
```

## Releases

Update the app and widget to the same version, run the release workflow manually to inspect the archives, and promote the verified tree to `main`. Maintainers tag that commit `vX.Y.Z`. The tag workflow builds separate app and widget archives, records checksums, and publishes them with build provenance.
