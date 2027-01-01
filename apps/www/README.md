# www

Marketing site and documentation for Pragma.

```bash
bun run dev:www   # from the repo root, then open http://localhost:3000
```

Marketing pages live in `src/app/(home)`; documentation is written as MDX in
`content/docs` and served at `/docs`.

## Publish a blog post

Add a `.md` or `.mdx` file directly under `content/blog/`. Its filename becomes the
`/blog/<filename>` URL. For example, `content/blog/my-new-post.md`:

```md
---
title: My new post
description: A short summary for the blog index and link previews.
date: "2026-09-24"
tags: [release]
cover:
  src: /blog/my-cover.png
  alt: Description of the cover image
video:
  src: https://example.com/launch-film.mp4
  poster: /blog/my-cover.png
  captions: /blog/my-captions.vtt
---

Write the post in Markdown here. MDX works too.
```

`title`, `description`, and a quoted ISO `date` are required. `tags`, `cover`, and
`video` are optional. `tags` accepts only the keys of `blogTagLabels` in
`src/lib/blog-utils.ts` (`release` shows a **New release** pill); add a tag there to
make it valid. Put local cover and poster files in `public/blog/` (or reuse an existing site image from the `public/` root) and include both
`src` and descriptive `alt` for a cover. A `video` needs a public HTTPS URL, a `poster`, and
appears as the featured media and an article player; it requires a WebVTT `captions`
file alongside it. `cover` remains its share image.
Fumadocs compiles the post, the newest date is featured at
`/blog`, and older posts appear below it. Run `bun run --filter www build` to verify
the new route.

See `AGENTS.md` for the full layout and conventions.

## Feature captures

The computer-use/live-board post shares real dev-app captures with the homepage:

- `public/media/live-agent-board.webp`: agent-test-sandbox with two saved drafts and
  three existing review worktrees; the other 33 worktrees were hidden, not deleted.
- `public/media/agent-board-*.webp`: focused screenshots of the draft cards, saved
  prompt editor, and fanout configuration. The homepage pairs the overview with the draft-card close-up;
  the article and guide show the overview and editor details separately.
- `public/media/computer-use.webp`: the Calculator preview and its paused controls.
  `computer-use-cursor.webp` is a close-up cropped from the same screenshot, including
  the visible cursor. The homepage uses this still.

These were captured through Codex computer use and cropped to keep the relevant controls
readable. The full-window computer-use still is retained for the article cover. No agent
was launched to create the board's sample drafts.

`public/blog/pragma-1-11.png` is an illustration, not a capture: the app's real
`AgentTrayList` rendered with sample agents over a drawn desktop. Its post says so.
