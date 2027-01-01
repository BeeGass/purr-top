# Security

Report a vulnerability through the repository's [private advisory form](https://github.com/BeeGass/purr-top/security/advisories/new). Include the affected version or commit, backend, operating system, and steps to reproduce with dummy data. Remove real job names, credentials, keys, and logs that identify users.

The desktop app uses the scheduler credentials of the signed-in user. Examples of security bugs include job operations triggered without a user action, credentials exposed to the panel, and unsafe handling of scheduler output. The widget is read-only and can disclose the visible queue on the desktop. For a vulnerability in the scheduler itself, use [purr's private advisory form](https://github.com/BeeGass/purr/security/advisories/new).
