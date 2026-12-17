/**
 * What a Mac window adds to a picture of the app. The browser that takes the
 * picture draws no traffic lights, and the app leaves room for them only in a
 * real window (`hasMacOverlayTitlebar`). For the README's pictures
 * (`readme-screenshots.mjs`) and the landing page's
 * (`site/hero-lab/capture-screens.ts`).
 */

/** The nav rail's room for the traffic lights. */
export const RAIL_CSS = 'nav > div:first-child { height: 46px !important; }'

const light = (color, x) =>
  `<span style="position:absolute;left:${x}px;top:0;width:12px;height:12px;border-radius:50%;background:${color};box-shadow:inset 0 0 0 0.5px rgb(0 0 0 / 0.2)"></span>`

/** The traffic lights, placed in a box the size of the window. */
export const TRAFFIC_LIGHTS = `<div style="position:absolute;z-index:9999;left:18px;top:17px">${light('#ff5f57', 0)}${light('#febc2e', 20)}${light('#28c840', 40)}</div>`
