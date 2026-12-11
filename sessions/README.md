# sessions/

Desktop v1 used this folder as the working directory of Jar-vis sessions. Desktop v2
starts voice sessions in the projects folder chosen in the app, and keeps its own files
in a data folder outside this repository.

The live test (`cargo test --test live opencode_round_trip -- --ignored`) still creates
and deletes a temporary session here. Everything in this folder except this README is
ignored by Git.
