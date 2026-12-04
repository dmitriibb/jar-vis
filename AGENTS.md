# Project guidance for agents

Jarvis is a public repository. Keep real household IP addresses, private
hostnames and URLs, passwords, API keys, tokens, private keys, provider
credentials, and household data out of Git. This applies to source,
documentation, examples, tests, generated files, and commit messages.

Store deployment settings in ignored local configuration such as `deploy/.env`
or a private secret store. Use placeholders and synthetic fixtures in tracked
files. Before committing or pushing, review the staged changes and every
outgoing commit for sensitive values.
