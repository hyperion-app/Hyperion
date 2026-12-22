# Writing a Hyperion add-on

An add-on is a single file, `<id>.hyperion`. It holds a manifest, JavaScript code and, if you want, an icon and translations. A person drags the file onto the Add-ons page in Hyperion, sees what the add-on will be allowed to do, and installs it.

The code runs in a sandbox inside Hyperion, not on the Spotify page. It can call the services of the Spotify core that its permissions cover, have its own page, add items to track and playlist menus, show short messages, store its own data and set timers. With the servers named in its manifest it can also use the internet. It has no access to files, other programs or the account token.

There is a working add-on in [no-repeats](../addons/no-repeats): it skips tracks that have already played today. Copy the folder and change it.

## Source folder

```
my-addon/
  manifest.json       manifest, required
  main.js             code, required
  icon.png            icon
  locales/en.json     translated strings
  locales/ru.json
  LICENSE             license
  THIRD-PARTY.txt     licenses of third-party code
  README.md
  author.sig          signature made with the Hyperion key; your add-on doesn't need it
```

The package can't contain any other files. A `.hyperion` file is a regular zip with these files at the root.

| What | Limit |
|---|---|
| whole package | 4 MB |
| main.js | 1 MB, UTF-8 |
| icon.png | 512 KB, a square PNG with a side of 128 to 1024 pixels (up to 64 KB for the catalog) |
| locales/*.json | 64 KB each, up to 20 languages |

Without `icon.png` Hyperion shows the default add-on icon.

## manifest.json

```json
{
  "format": 1,
  "id": "pause-at-night",
  "name": "Pause at night",
  "description": "Pauses the music at midnight.",
  "translations": {
    "ru": { "name": "Пауза ночью", "description": "Ставит музыку на паузу в полночь." }
  },
  "version": "1.0",
  "author": "Your name",
  "homepage": "https://example.com",
  "license": "MIT",
  "main": "main.js",
  "icon": "icon.png",
  "default_locale": "en",
  "permissions": ["player"],
  "min_hyperion": "0.1.52"
}
```

| Field | Required | What it is |
|---|---|---|
| `format` | yes | always 1 |
| `id` | yes | lowercase Latin letters, digits, `-` and `_`, up to 64 characters; don't change it after the first release |
| `name` | yes | up to 60 characters; can't contain "Hyperion" or "Spotify", also when they are spelled with similar letters |
| `description` | yes | up to 3000 characters and 80 lines, paragraphs are fine, but not several empty lines in a row; the card shows the beginning, the install window shows all of it |
| `version` | yes | numbers separated by dots |
| `author` | yes | up to 60 characters; the same rule about names |
| `translations` | no | name and description in other languages |
| `homepage`, `license` | no | an `https://` address, the name of the license |
| `main`, `icon` | no | only `main.js` and `icon.png` |
| `default_locale` | if there is a `locales` folder | the language a string is taken from when the window language doesn't have it |
| `permissions` | no | regular permissions |
| `services` | no | special access |
| `hosts` | no | up to 10 servers the add-on talks to, such as `api.example.com`; needs `min_hyperion` 0.1.52 or later |
| `min_hyperion` | no | the oldest Hyperion version the add-on works with |
| `updates` | no | your GitHub repository, exactly `https://github.com/<owner>/<repository>`; needs `author_key` |
| `author_key` | no | your public key; `addon-pack --key` fills it in |

A package with an unknown or misspelled field won't build.

## Code

```js
const PLAYER = 'spotify.player.esperanto.proto.ContextPlayer';
let timer;

hyperion.addon({
  start() {
    timer = setInterval(() => {
      const now = new Date();
      if (now.getHours() === 0 && now.getMinutes() === 0) {
        hyperion.call(PLAYER, 'pause', {}).catch(e => hyperion.log(e));
      }
    }, 30000);
  },
  stop() {
    clearInterval(timer);
  },
});
```

Call `hyperion.addon({ start, stop })` once while the file loads. `start()` runs when the add-on is turned on and `stop()` when it is turned off. Both can be `async` and can return a string for the log. If `start()` throws, the add-on stops and its card says so. When the Spotify page reloads, the add-on starts again without a `stop()` call.

| Call | What it does |
|---|---|
| `hyperion.call(service, method, data)` | a promise with the answer from the core |
| `hyperion.subscribe(service, method, data, fn)` | calls `fn(event)` on every change; returns `{ cancel() }` |
| `hyperion.storage.get(key)`, `set(key, value)`, `remove(key)`, `keys()` | the add-on's own storage, up to 256 KB; it survives a restart and is deleted together with the add-on |
| `hyperion.page(items)` | the add-on's page, see [Window](#window) |
| `hyperion.menu(where, label, fn)` | an item in the track or playlist menu; returns `{ remove() }` |
| `hyperion.toast(text)` | a short message at the bottom of the window |
| `hyperion.fetch(url, options)` | a request to the internet, see [Internet](#internet) |
| `hyperion.locale` | window language: `ru`, `en`, `uk`, `pl` |
| `hyperion.t(key, { name: value })` | a string from `locales` |
| `hyperion.onLocale(fn)` | the window language has changed; returns `{ cancel() }` |
| `hyperion.log(...)`, `console.log(...)` | a line in the log, `%LOCALAPPDATA%\Hyperion\hyperion.log` |
| `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` | timers, 10 ms at the shortest |

Standard JavaScript objects are available. There is no `fetch`, `require`, `window`, `document`, `eval`, `new Function` or `import()`.

Data is passed as JSON. Integers above 2^53 come and go as `BigInt`, binary fields as `Uint8Array`. The only addresses allowed in the data are Spotify's own (`https://open.spotify.com`, `*.scdn.co`, `*.spotifycdn.com`, `context://spotify:…`) and `http://localhost/`. A call with any other address is rejected.

## Window

An add-on describes what to show, and Hyperion draws it in its own style. There is no HTML or CSS. `page`, `menu`, `toast` and `fetch` need Hyperion 0.1.52: set `min_hyperion`.

### Page

```js
let loud = false;

function draw() {
  hyperion.page([
    { type: 'section', title: 'Volume' },
    { type: 'switch', title: 'Loud', value: loud, onChange(value) { loud = value; draw(); } },
    { type: 'button', title: 'Start over', label: 'Reset', onClick() { loud = false; draw(); } },
  ]);
}
```

Each call replaces the whole page, so keep your state in variables and call it again after every change. While the add-on is on, its card has a button that opens the page. An empty list removes the page.

| `type` | Fields |
|---|---|
| `section` | `title`; the items after it go into a new block |
| `text` | `text`, up to 1000 characters |
| `switch` | `title`, `hint`, `value` (true or false), `onChange(value)` |
| `select` | `title`, `hint`, `options` (up to 12 strings or `{ value, title }`), `value`, `onChange(value)` |
| `input` | `title`, `hint`, `value`, `placeholder`, `onChange(text)`; called when the person stops typing |
| `button` | `title`, `hint`, `label`, `onClick()` |

All of them except `section` and `text` accept `disabled: true`. A page can have up to 200 items. An item with an unknown type or field is an error.

Hyperion always shows the name and author of the add-on above its page. Don't ask for passwords: a page with an input field warns people not to enter them.

### Menu items

```js
hyperion.menu('track', 'Allow a repeat', ({ uri, title, artists }) => { ... });
```

`where` is `'track'`, `'playlist'` or an array of both. An add-on can have up to 3 items, each up to 40 characters long. The name of the add-on is shown under the item. No permission is needed: the add-on only learns about the track or playlist the person clicked.

### Messages

`hyperion.toast('Skipped')` shows "Name of the add-on: Skipped" for a few seconds. Up to 3 messages in a row, then one every 10 seconds.

## Internet

```json
"hosts": ["api.example.com"],
"min_hyperion": "0.1.52"
```

```js
const r = await hyperion.fetch('https://api.example.com/search?q=1', {
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify({ a: 1 }),
});
if (r.ok) hyperion.log(r.status, r.json());
```

The answer has `status`, `ok`, `url`, `headers`, `text()` and `json()`. Only text is supported.

- Hyperion makes the request, and only over https to the servers in `hosts`. Names must match exactly: `example.com` doesn't include `api.example.com`. The same goes for redirects.
- Spotify servers, IP addresses and anything in the home network can't be used.
- The install window lists the servers. If the add-on can also see the person's music, it says that this data may be sent there. This includes what earlier versions of the add-on were allowed to see.
- `Host`, `Cookie`, `User-Agent`, `Proxy-*` and `Sec-*` headers can't be set. Cookies are not kept.
- A request body can be up to 256 KB and an answer up to 1 MB. An answer has to arrive within 30 seconds. A parsed JSON answer takes many times more memory than its text, and the limit for the whole add-on is 16 MB, so ask the server for small portions.

The internet works for add-ons from the catalog. For add-ons installed from a file it works only while developer mode is on.

### Developer mode

The switch is at the end of Settings. It opens the internet to add-ons installed from a file, so that you can test yours before submitting it. Turn it off when you are done.

## Translations

`locales/<language>.json` is a flat dictionary of strings:

```json
{ "paused": "Paused at {time}" }
```

`hyperion.t('paused', { time: '00:00' })` takes the string in the window language, then in `default_locale`. If neither has it, you get the key itself.

## Permissions

| `permissions` | What it allows |
|---|---|
| `player-read` | see what's playing, the queue and the volume |
| `player` | the same, and control music, the queue and the volume |
| `library-read` | see the library and playlists |
| `library` | the same, and change them |
| `history` | see what was played recently |

Methods by permission:

| Service | Reading | Changing |
|---|---|---|
| `spotify.player.esperanto.proto.ContextPlayer` | `getState`*, `getQueue`*, `getPositionState`, `getError`* | `play`, `pause`, `resume`, `skipNext`, `skipPrev`, `seekTo`, `stop`, `setOptions`, `setRepeatingContext`, `setRepeatingTrack`, `setShufflingContext`, `setQueue`, `addToQueue`, `playAsNextInQueue`, `setSleepTimer` |
| `spotify.playback_esperanto.proto.PlaybackService` | `getVolume`, `subVolume`*, `getPlaybackInfo`, `subPlaybackInfo`*, `subPosition`* | `setVolume`, `raiseVolume`, `lowerVolume` |
| `spotify.your_library_esperanto.proto.YourLibraryService` | `all`, `streamAll`*, `contains`, `streamContains`*, `decorate`, `streamDecorate`* | `pin`, `unPin`, `movePin` |
| `spotify.playlist_esperanto.proto.PlaylistDataService` | `find`, `get`, `subscribe`*, `multiGet` | |
| `spotify.playlist_esperanto.proto.RootlistDataService` | `get`, `subscribe`* | |
| `spotify.playlist_esperanto.proto.PlaylistService` | | `modify`, `copy` |
| `spotify.playlist_esperanto.proto.RootlistModificationService` | | `modify` |
| `spotify.collection_esperanto.proto.CollectionService` | `contains`, `streamContains`*, `getTrackList`, `streamTrackList`*, `getArtistTrackList`, `streamArtistTrackList`*, `getArtistView`, `streamArtistView`* | `add`, `remove`, `ban`, `unban` |
| `spotify.collection_platform_esperanto.proto.CollectionPlatformService` | `contains`, `streamContains`*, `get`, `streamGet`* | `add`, `remove` |

`history`: `spotify.recently_played_esperanto.proto.RecentlyPlayedService` (`stream`*, `tracks`) and the player's `getPlayHistory`*. An asterisk marks a subscription: use `hyperion.subscribe` for it.

These services are internal, and any Spotify update can change them. Test your add-on after updates and handle errors.

### Special access

You can ask for another service of the core by its exact name with an exact list of methods:

```json
"services": {
  "spotify.product_state.esperanto.proto.ProductState": ["getValues", "subValues"]
}
```

The install window shows it in red as "Change how Spotify works inside". Ask only for what the add-on can't work without. Services for sign-in and tokens, network, files, storage, client settings, other devices and reporting are always closed: a package that asks for them won't build or install.

## Limits

| What | Limit |
|---|---|
| memory | 16 MB |
| one uninterrupted computation | 2 seconds of CPU time |
| average load | a tenth of one core, with 5 seconds to spare |
| calls to the core | 400 in a row, then 5 per second; up to 300 waiting for an answer |
| subscriptions, timers | 100, 500 |
| internet requests | 60 in a row, then 1 per second; up to 6 at the same time |

An add-on that goes over the memory or time limit is stopped until it is turned on again.

## Building a package

From the Hyperion source folder:

```
cargo run -p hyperion-release -- addon-pack <folder> [where to put it]
```

It runs the same checks as the installation: if the package builds, Hyperion will accept it. The same sources always give the same file.

Without the source code: put the files into a zip (deflate compression, files at the root, no password) and name it `<id>.hyperion`. If something is missing, Hyperion will say so when you install the file and write the details to the log.

## Updates

Add-ons from the catalog are updated through the catalog. An add-on installed from a file can be updated from your own GitHub releases.

1. Create your key once and keep it outside any repository: `cargo run -p hyperion-release -- addon-keygen <file>`. Back it up and never share it: without it you can't update your add-on.
2. Add `"updates": "https://github.com/<owner>/<repository>"` and `"min_hyperion": "0.1.48"` to manifest.json. Older versions of Hyperion can't install add-ons with a key.
3. Build and sign: `cargo run -p hyperion-release -- addon-pack <folder> <output folder> --key <file>`. This adds `author_key` to manifest.json, writes `update.sig` next to your sources and creates `<id>.hyperion` and `<id>.json`.
4. Attach both files to a new GitHub release. It must be the latest release, not a draft or a pre-release.

For every update, raise `version` and repeat steps 3 and 4 with the same key.

Hyperion checks for updates when the Add-ons page is opened, at most once every 6 hours per add-on, and shows an update button on the card. It accepts only a newer version signed with the same key. If the update needs more permissions, Hyperion asks first.

If someone later installs a file with the same id but a different key, or without one, the install window warns that the author may be different. Your key doesn't give the "Verified" mark.

### When Spotify changes

If your add-on calls a service or method that the installed version of Spotify doesn't have, the call is rejected and the card says "Doesn't work with this version of Spotify". The add-on is started again after Spotify is updated. Don't call methods just to see whether they exist: that shows the same message.

## Sharing an add-on

Put the `.hyperion` file into a GitHub release and add the topic `hyperion-addon` to the repository. Then people can find it in [the list](https://github.com/topics/hyperion-addon) that the Catalog tab links to. Add-ons from this list are not checked and are marked "Not verified".

## Trust and the catalog

Hyperion remembers the SHA-256 of the file a person has allowed. If the file changes, or appears in the folder on its own, the add-on won't run until the person allows it again.

Add-ons from the Hyperion catalog and add-ons signed with the Hyperion key are marked "Verified". All others are marked "Not verified", and the install window warns that they are not in the catalog. How to get into the catalog: [hyperion-app/addons](https://github.com/hyperion-app/addons). A new add-on is installed turned off. An update takes one click. Hyperion asks first if it needs more permissions than the previous version, has another name or author, or gets the internet for the first time. An add-on that turns out to be harmful can be recalled through the catalog: Hyperion stops it and doesn't let anyone install that file.
