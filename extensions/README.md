# Extensions Included in Nginized

This directory contains built-in and bundled extensions inherited from the upstream Zed repository. The extension code, API, and upstream registry are maintained by the upstream Zed project and its contributors; Nginized is a community fork and does not claim to maintain the upstream registry or independently certify every extension.

For the upstream extension registry, see the [`zed-industries/extensions`](https://github.com/zed-industries/extensions) repository and the [`zed-extensions`](https://github.com/zed-extensions) organization. Those are upstream services and repositories, not Nginized-operated infrastructure.

## Structure

Nginized inherits built-in support for a number of languages without requiring an extension. Their grammars, queries, and configs are under [`crates/grammars/src`](../crates/grammars/src), and their language server adapters under [`crates/languages/src`](../crates/languages/src).

Support for other languages is provided through extensions. This directory ([extensions/](../extensions/)) contains extensions inherited from upstream. They use the [`zed_extension_api`](https://docs.rs/zed_extension_api/latest/zed_extension_api/) crate available to extensions for providing language servers, tree-sitter grammars, and tree-sitter queries. Upstream extension documentation links remain at [zed.dev/extensions](https://zed.dev/extensions) and [the upstream language extension docs](https://zed.dev/docs/extensions/languages#language-servers).

## Dev Extensions

See [Developing Extensions Locally](../docs/src/extensions/developing-extensions.md) in the Nginized manual for how to work with an extension in this tree. Upstream extension publishing goes through the upstream registry review process; see [Publishing Extensions](../docs/src/extensions/publishing/overview.md).
