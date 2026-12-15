---
title: Updating an Extension
description: "Ship new versions of your published extension."
---

# Updating an Extension {#updating-an-extension}

> **Upstream registry process:** Extension publishing, review, and the `zed-extensions` / `zed-industries/extensions` repositories are operated by upstream Zed Industries. Nginized is a community fork and does not operate this registry or its review process. The steps and policies on this page are inherited from upstream and apply to submissions to the upstream registry; contact upstream maintainers for registry decisions.

To update an extension, open a PR to [the `zed-industries/extensions` repo](https://github.com/zed-industries/extensions).

> Update PRs are subject to the same [pull request rules](./publishing-guide.md#pull-request-rules) as new submissions.

In your PR, do the following:

1. Update the extension's submodule to the commit of the new version. For this, you can run

```sh
# From the root of the repository:
git submodule update --remote extensions/your-extension-name
```

to update your extension to the latest commit available in your remote repository.

2. Update the `version` field for the extension in `extensions.toml`.
   - Make sure the `version` matches the one set in `extension.toml` at the particular commit.

If you'd like to automate this process, there is a [community GitHub Action](https://github.com/huacnlee/zed-extension-action) you can use.

For questions around maintaining (or no longer maintaining) your extension, see the [FAQ](./faq.md).
