# WebAssembly client

`forgebrain_frontend.wasm` is built, not committed — a binary artefact in Git is
a merge conflict waiting to happen, and it must be rebuilt from the same source
as the server anyway.

```sh
./tools/dev/build_web.sh      # release build into this directory
```

The server serves exactly `/wasm/forgebrain_frontend.wasm`; with the file absent
the page still renders (the server pre-renders every route), and the client
simply cannot take over.

The exported ABI is fixed and `web/boot.js` depends on it:

| export | meaning |
| --- | --- |
| `fb_alloc(len) -> ptr` | allocate an input buffer |
| `fb_handle(ptr, len) -> handle` | handle one JSON message, return a reply handle |
| `fb_len(handle) -> len` | length of a reply |
| `fb_release(handle)` | free a reply |
| `fb_render() -> handle` | render the current state |
| `fb_route() -> handle` | the canonical path of the current route |

A reply is `{"html": "...", "effects": [...], "focus": "key"?}`.
