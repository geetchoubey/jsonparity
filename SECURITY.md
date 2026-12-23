# Security policy

## Reporting a vulnerability

Please report security issues privately. Do not open a public issue.

Use GitHub's private vulnerability reporting: go to the
[Security tab](https://github.com/geetchoubey/jsonparity/security/advisories/new)
and choose "Report a vulnerability".

Include what you found, the steps to reproduce it, and the browser and
version you used. You will get a reply as soon as the maintainer can read it.

## Scope

JSON Parity compares documents entirely in your browser. Nothing is uploaded
and there is no backend that processes documents. Reports that matter most:

- Anything that sends document contents off the device.
- Script injection through crafted JSON or file names.
- Weaknesses in the content security policy or the service worker.
- Vulnerable dependencies that affect the shipped site.

## Supported versions

Only the latest release on `main`, as served at https://jsonparity.com, is
supported.
