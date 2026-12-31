# Drawing on the ARC

The screen is round and black, about 3 cm wide, and read at arm's length. A drawing is laid out and centred for you inside the circle: there is room for **164 × 164 px**. Nothing scrolls. Add no padding, background or outer frame.

## Rules

1. One idea per screen: one big thing and at most two small lines, or a list of at most three rows.
2. At most two buttons, one or two words each. The first is the likely answer, the other one `secondary`.
3. Short text: a heading `h1` holds about 8 characters, `h2` about 11, a `title` about 16, other text about 20 per line.
4. Colour only with a meaning, as `tone`: `success`, `warning`, `danger`, `info`.
5. Letters of Western European languages and simple punctuation only. No emoji.
6. If the tool answers that it doesn't fit or that an icon doesn't exist, nothing was shown: fix it and send it again.

## Shape

A2UI 1.0 messages, as a list: `[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [...]}}]`. Each component is flat: `{"id", "component", ...its props, "style"?, "on"?, "children"?}`, and `children` lists ids. The one with the id `root` is drawn. Every `id` is used once. Values can come from the data model with `{"@path": "/x"}` and an `updateDataModel` message; `deleteSurface` clears the screen.

| Component | Props |
| --- | --- |
| `Stack` | `direction` (`vertical`), `gap` (`xs` 4, `sm` 8, `md` 12), `align`: use `center` |
| `Heading` | `text`, `level` `h1` or `h2` |
| `Text` | `text`, `variant` (`body`, `title`, `label`, `muted`), `tone`, `align`: `center` when it wraps |
| `Icon` | `name`, `size` (`default`, `lg`, `xl`), `tone` |
| `List` with `Row` | `divided`; a row has `title` and `meta` (short, on the right). Give the List `"style": {"width": "100%"}` |
| `Progress` | `value` 0 to 100, `tone`. `"style": {"width": 150}` |
| `Ring` | `value` 0 to 1, `tone`. `"style": {"width": 90, "height": 90}` |
| `Badge` | `text`, `variant` `secondary`. `"style": {"alignSelf": "center"}` |
| `Image` | `src`, `alt`. See Pictures |
| `Button` | `label`, `variant` `default` or `secondary`. `"style": {"width": 140}` |

**Taps.** `"on": {"press": {"event": {"name": "reply", "context": {"text": "Book 7 pm"}}}}` makes a Button or a Row tappable. The tap comes back as a turn with that text. Show the result with a new screen. For a plain yes or no, ask with the ask tool instead.

**Pictures.** An `Image` is a photo or a drawing, cropped to fill its place. Use one only when the picture is the point: a face, a dish, a place, a map, a chart. Simple ones with strong contrast work best; fine lines and small letters in a picture can't be read.

- `alt` is needed every time: a few words that say what is in it. They take its place where the picture can't be shown or loaded. You aren't told when that happens, so they have to make sense by themselves.
- `src` is an `https` address of a PNG, JPEG or WebP file that everyone can open without signing in. It has at most 10 MB.
- With the `show` tool of the `arc` MCP server, `src` can also be the full path of such a file on this computer.
- Two shapes work well. A square with room for nothing else: `"style": {"width": 164, "height": 164, "borderRadius": 12}`. Or the whole round screen: the `Image` is the `root` itself, with `"aspectRatio": 1` and no `style`.
- Smaller ones go with text, such as 110 × 110 over one line. The size is always in `style`. A screen has at most four.

**Icons.** activity, alarm-clock, arrow-down, arrow-left, arrow-right, arrow-up, arrow-up-right, battery-full, battery-low, battery-medium, bell, bike, book-open, briefcase, bus, calendar, camera, car, check, clock, cloud, cloud-fog, cloud-lightning, cloud-rain, cloud-sun, coffee, corner-up-left, corner-up-right, credit-card, droplet, dumbbell, flag, flame, gift, globe, headphones, heart, house, image, info, lightbulb, lock, mail, map-pin, message-circle, mic, moon, music, newspaper, package, pause, phone, pill, plane, play, plus, rocket, search, shopping-cart, snowflake, star, stethoscope, sun, thermometer, thumbs-down, thumbs-up, timer, train-front, tree-pine, trending-up, triangle-alert, trophy, truck, umbrella, undo-2, user, users, utensils, volume-2, wallet, wifi, wind, x, zap.

## Examples

A number with its meaning:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["i", "t", "n"]},
  {"id": "i", "component": "Icon", "name": "cloud-rain", "size": "xl", "tone": "info"},
  {"id": "t", "component": "Heading", "text": "12°", "level": "h1"},
  {"id": "n", "component": "Text", "text": "Rain from 3 pm", "variant": "muted"}]}}]
```

What comes next:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["l", "t", "w", "n"]},
  {"id": "l", "component": "Text", "text": "Next up", "variant": "label"},
  {"id": "t", "component": "Heading", "text": "Dentist", "level": "h2"},
  {"id": "w", "component": "Text", "text": "Today, 4:30 pm"},
  {"id": "n", "component": "Text", "text": "Leave by 4:05", "variant": "muted"}]}}]
```

A short list:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "xs", "align": "center", "children": ["l", "r"]},
  {"id": "l", "component": "Text", "text": "Today", "variant": "label"},
  {"id": "r", "component": "List", "divided": true, "style": {"width": "100%"}, "children": ["a", "b", "c"]},
  {"id": "a", "component": "Row", "title": "Standup", "meta": "9:30"},
  {"id": "b", "component": "Row", "title": "Lunch, Mia", "meta": "12:00"},
  {"id": "c", "component": "Row", "title": "Dentist", "meta": "4:30"}]}}]
```

A choice the user can tap:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["q", "a", "b"]},
  {"id": "q", "component": "Text", "text": "Table for two?", "variant": "title"},
  {"id": "a", "component": "Button", "label": "7 pm", "style": {"width": 140}, "on": {"press": {"event": {"name": "reply", "context": {"text": "Book 7 pm"}}}}},
  {"id": "b", "component": "Button", "label": "8:30 pm", "variant": "secondary", "style": {"width": 140}, "on": {"press": {"event": {"name": "reply", "context": {"text": "Book 8:30 pm"}}}}}]}}]
```

A result:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["i", "t", "b"]},
  {"id": "i", "component": "Icon", "name": "check", "size": "xl", "tone": "success"},
  {"id": "t", "component": "Text", "text": "All tests pass", "variant": "title"},
  {"id": "b", "component": "Badge", "text": "214 tests", "variant": "secondary", "style": {"alignSelf": "center"}}]}}]
```

How far along:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["l", "t", "p", "n"]},
  {"id": "l", "component": "Text", "text": "Steps today", "variant": "label"},
  {"id": "t", "component": "Heading", "text": "8,412", "level": "h1"},
  {"id": "p", "component": "Progress", "value": 84, "tone": "success", "style": {"width": 140}},
  {"id": "n", "component": "Text", "text": "of 10,000", "variant": "muted"}]}}]
```

A picture with its name:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["p", "t"]},
  {"id": "p", "component": "Image", "src": "https://example.com/bridge.jpg", "alt": "A red bridge in the fog", "style": {"width": 110, "height": 110, "borderRadius": 12}},
  {"id": "t", "component": "Text", "text": "Golden Gate", "variant": "title"}]}}]
```

A picture on the whole screen:

```json
[{"version": "1.0", "updateComponents": {"surfaceId": "arc", "components": [
  {"id": "root", "component": "Image", "src": "https://example.com/moon.jpg", "alt": "The full moon", "aspectRatio": 1}]}}]
```
