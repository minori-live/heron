import type { Options } from "unplugin-fonts/types"

export const heronFontsOptions = {
  fontsource: {
    families: [
      {
        name: "Inter Variable",
        variable: { wght: true }
      },
      {
        name: "Barlow Condensed",
        weights: [400, 500, 600, 700],
        styles: ["normal"],
        subset: "latin"
      },
      {
        name: "Cascadia Mono Variable",
        variable: { wght: true }
      }
    ]
  }
} satisfies Options
