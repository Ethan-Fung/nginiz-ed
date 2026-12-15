---
title: Authenticate with Upstream Zed Services
description: "Sign in to the upstream Zed account used by Nginized for collaboration and hosted AI services. Signing in is optional for most editing features."
---

# Authentication

> **Upstream service:** Sign-in, real-time collaboration, hosted models, billing, and organization features connect to services operated by Zed Industries (`zed.dev`, `collab.zed.dev`, and related endpoints). Those accounts and services are governed by upstream Zed terms and privacy policies. Nginized is a community-maintained fork and does not operate those accounts or services. You can use most editing features without signing in.

## What Features Require Signing In?

1. All real-time [collaboration features](./collaboration/overview.md).
2. [LLM-powered features](./ai/overview.md) when you use Zed-hosted models or other upstream account-backed AI services. To use AI without signing in, [bring and configure your own API keys](./ai/use-api-access.md).

Features that work on local files, language servers, extensions, and locally configured model providers do not require an account.

## Signing In

The client uses GitHub's OAuth flow to authenticate with the upstream service. It requests the `read:user` GitHub scope, which grants read-only access to your GitHub profile information.

1. Open Nginized and click the **Sign In** button in the top-right corner of the window, or run the {#action client::SignIn} command from the command palette (`Cmd+Shift+P` on macOS or `Ctrl+Shift+P` on Windows/Linux).
2. Your default web browser opens the upstream Zed sign-in page.
3. Authenticate with your GitHub account when prompted.
4. After successful authentication, the browser displays a confirmation and you are signed in.

> **Note:** If you are behind a corporate firewall, ensure connections to `zed.dev` and `collab.zed.dev` are allowed for sign-in and upstream services. These domains belong to Zed Industries, not Nginized.

If you prefer not to sign in, you can hide the sign-in button with the `show_sign_in` setting. See [Visual Customization](./visual-customization.md) for details.

## Signing Out

To sign out, either:

- Click the profile icon in the upper right corner and choose **Sign Out**, or
- Open the command palette and run the {#action client::SignOut} command.

## Email Addresses {#email}

Your upstream Zed account's email address comes from GitHub OAuth. If you have a public email address it is used; otherwise your primary GitHub email is used. You can manage the email associated with the upstream account at [zed.dev](https://zed.dev/sign_in).

Billing for upstream paid plans is processed by Zed Industries through its payment provider and uses the upstream account's email address. Changes to an upstream account email address do not automatically update the billing email. See [Updating Billing Information](./account/billing.md#updating-billing-info) for how to change the billing email for an upstream subscription. Nginized does not receive or operate that billing relationship.

## Troubleshooting Sign-In

- If the browser does not open, copy the sign-in URL shown by the client or check that a default browser is configured.
- If the callback does not complete, confirm that firewall or proxy rules allow `zed.dev` and `collab.zed.dev`.
- For problems with the upstream account itself, subscription, or hosted service access, use the support channels described on the upstream service pages. For client-side crashes during sign-in, follow [Troubleshooting](./troubleshooting.md) and include redacted logs.
