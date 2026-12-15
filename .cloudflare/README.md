# Cloudflare Workers (upstream deployment notes)

> These workers and deployment notes are inherited from upstream Zed and are guarded for upstream deployment. They are not used to publish Nginized documentation; see docs/README.md for the fork's local build and review workflow.

We have two cloudflare workers that let us serve some assets of this repo
from Cloudflare.

- `open-source-website-assets` is used for `install.sh`
- `docs-proxy` is used for `https://zed.dev/docs`

During docs deployments, both of these (and the files they depend on) are uploaded to Cloudflare.

### Deployment

These functions are deployed by the docs deployment workflows. Worker Rules in Cloudflare intercept requests to zed.dev and proxy them to the appropriate workers.

### Testing

You can use [wrangler](https://developers.cloudflare.com/workers/cli-wrangler/install-update) to test these workers locally, or to deploy custom versions.
