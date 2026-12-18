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

`{"version": "1.0", "root": node}`. A node is `{"id", "component", "props"?, "style"?, "on"?, "children"?}`. Every `id` is used once.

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
| `Button` | `label`, `variant` `default` or `secondary`. `"style": {"width": 140}` |

**Taps.** `"on": {"press": {"event": {"name": "reply", "context": {"text": "Book 7 pm"}}}}` makes a Button or a Row tappable. The tap comes back as a turn with that text. Show the result with a new screen. For a plain yes or no, ask with the ask tool instead.

**Icons.** activity, arrow-down, arrow-left, arrow-right, arrow-up, arrow-up-right, battery-medium, bell, book-open, briefcase, calendar, camera, car, check, clock, cloud, coffee, credit-card, droplet, dumbbell, flag, flame, gift, globe, headphones, heart, house, image, info, lightbulb, lock, mail, map-pin, message-circle, mic, moon, music, newspaper, package, phone, plane, play, pause, plus, rocket, search, shopping-cart, star, stethoscope, sun, tree-pine, trending-up, triangle-alert, trophy, truck, user, users, volume-2, wallet, wifi, x, zap.

## Examples

A number with its meaning:

```json
{"version": "1.0", "root": {"id": "s", "component": "Stack", "props": {"gap": "sm", "align": "center"}, "children": [
  {"id": "i", "component": "Icon", "props": {"name": "droplet", "size": "xl", "tone": "info"}},
  {"id": "t", "component": "Heading", "props": {"text": "12°", "level": "h1"}},
  {"id": "n", "component": "Text", "props": {"text": "Rain from 3 pm", "variant": "muted"}}]}}
```

What comes next:

```json
{"version": "1.0", "root": {"id": "s", "component": "Stack", "props": {"gap": "sm", "align": "center"}, "children": [
  {"id": "l", "component": "Text", "props": {"text": "Next up", "variant": "label"}},
  {"id": "t", "component": "Heading", "props": {"text": "Dentist", "level": "h2"}},
  {"id": "w", "component": "Text", "props": {"text": "Today, 4:30 pm"}},
  {"id": "n", "component": "Text", "props": {"text": "Leave by 4:05", "variant": "muted"}}]}}
```

A short list:

```json
{"version": "1.0", "root": {"id": "s", "component": "Stack", "props": {"gap": "xs", "align": "center"}, "children": [
  {"id": "l", "component": "Text", "props": {"text": "Today", "variant": "label"}},
  {"id": "r", "component": "List", "props": {"divided": true}, "style": {"width": "100%"}, "children": [
    {"id": "a", "component": "Row", "props": {"title": "Standup", "meta": "9:30"}},
    {"id": "b", "component": "Row", "props": {"title": "Lunch, Mia", "meta": "12:00"}},
    {"id": "c", "component": "Row", "props": {"title": "Dentist", "meta": "4:30"}}]}]}}
```

A choice the user can tap:

```json
{"version": "1.0", "root": {"id": "s", "component": "Stack", "props": {"gap": "sm", "align": "center"}, "children": [
  {"id": "q", "component": "Text", "props": {"text": "Table for two?", "variant": "title"}},
  {"id": "a", "component": "Button", "props": {"label": "7 pm"}, "style": {"width": 140}, "on": {"press": {"event": {"name": "reply", "context": {"text": "Book 7 pm"}}}}},
  {"id": "b", "component": "Button", "props": {"label": "8:30 pm", "variant": "secondary"}, "style": {"width": 140}, "on": {"press": {"event": {"name": "reply", "context": {"text": "Book 8:30 pm"}}}}}]}}
```

A result:

```json
{"version": "1.0", "root": {"id": "s", "component": "Stack", "props": {"gap": "sm", "align": "center"}, "children": [
  {"id": "i", "component": "Icon", "props": {"name": "check", "size": "xl", "tone": "success"}},
  {"id": "t", "component": "Text", "props": {"text": "All tests pass", "variant": "title"}},
  {"id": "b", "component": "Badge", "props": {"text": "214 tests", "variant": "secondary"}, "style": {"alignSelf": "center"}}]}}
```

How far along:

```json
{"version": "1.0", "root": {"id": "s", "component": "Stack", "props": {"gap": "sm", "align": "center"}, "children": [
  {"id": "l", "component": "Text", "props": {"text": "Steps today", "variant": "label"}},
  {"id": "t", "component": "Heading", "props": {"text": "8,412", "level": "h1"}},
  {"id": "p", "component": "Progress", "props": {"value": 84, "tone": "success"}, "style": {"width": 140}},
  {"id": "n", "component": "Text", "props": {"text": "of 10,000", "variant": "muted"}}]}}
```
