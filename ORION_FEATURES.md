# Updater feature list (behavior modelled on Orion Store)

Build from this description only. Do not open, read or copy `Orion-Store-main.zip`, including from Git history. Version 1 is an app updating itself on Android. Numbers below are Orion's behavior and are starting defaults.

## Checking
- Manual check, plus periodic background checks that survive reboot. Interval is configurable, minimum 15 minutes, and can be turned off.
- Background checks respect a Wi-Fi-only setting and wait while battery or storage is low.
- Use the version Android reports as installed, not a previously saved value.
- Fall back to the last cached release information when offline.
- The background pass stands aside while the app's own update screen is open.

## Choosing an update
- Compare versions properly, including pre-releases. Never offer an older version.
- Stable channel by default, beta by opt-in. A beta user moves to stable once stable catches up.
- Pick the file that matches the device's CPU architecture.
- Users can skip one version, snooze for a week, or stop update prompts.
- **Required updates:** below a minimum version, the update screen cannot be dismissed. Otherwise it can.

## Downloading
- Keeps running in the background with a progress notification.
- Resume partial downloads. Retry up to 3 times with increasing delays.
- Stop at once on client errors or when a web page arrives instead of a file. Retry timeouts, rate limits and server errors.
- Large files (about 4 MB and up) use 4 parallel ranges when the server supports them, falling back to one stream. Resume only if the file on the server is unchanged.
- Write to a temporary file and rename when complete. Cancel removes partial data.
- A required update skips the download queue. Ask before using mobile data for it.
- Reuse a finished download instead of fetching it again.
- Send private-repo access tokens only to the host they belong to.

## Checking the file
- It must be a valid app package with the same package name as the installed app.
- Detect a signing certificate that differs from the installed app and explain it.
- Delete files that fail.

## Installing
- Ask for the "install unknown apps" permission when needed.
- Use Android's package installer, including split packages.
- On Android 12+, try to install without a prompt where Android allows it. If Android asks for confirmation in the background, keep the file and notify the user to tap to install.
- Confirm success by reading the installed version afterwards.
- On failure, show a plain-language reason and offer to save the file for manual install.
- If the app closed after downloading a required update, resume at the install step.
- Delete the file after a successful install.

## Reporting
- Notify when an update is ready, needs the user, or was installed.
- Keep a short history of background results without duplicates.

## Additions Orion's updater code did not show (required here)
- Signed release manifest, checksum and size verification, expiry, and protection against replayed or downgraded manifests.
- HTTPS only.

## Not in version 1 (ask me before adding)
- Updating other apps or a store catalog.
- Root, Shizuku, Dhizuku or wireless-debugging installs.
- Virus scanning.
