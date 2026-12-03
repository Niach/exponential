// GENERATED from packages/domain-contract/fixtures/design-system-pages.json
// (`tokenGroups`, `specimen`, `fontSpecs`, `fontFallbacks`) by hand-run
// script; DesignSystemPagesTests locks every part against the fixture.

public extension DesignSystems {
    /// THE TOKEN EDITOR's groups in order (`tokenGroups`).
    static let tokenGroups: [TokenGroup] = [
        TokenGroup(id: "base", modeSwitch: false, fields: [
            TokenField(path: "theme.extends", label: "Based on", kind: .select, options: "$builtinThemes", resettable: false),
            TokenField(path: "density", label: "Density", kind: .select, options: "$densities"),
        ]),
        TokenGroup(id: "color", modeSwitch: true, fields: [
            TokenField(path: "theme.modes.{mode}.color.background", label: "Background", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.foreground", label: "Foreground", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.primary", label: "Primary", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.primaryForeground", label: "On primary", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.secondary", label: "Secondary", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.muted", label: "Muted", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.mutedForeground", label: "Muted text", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.accent", label: "Accent", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.card", label: "Card", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.border", label: "Border", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.ring", label: "Focus ring", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.destructive", label: "Destructive", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.success", label: "Success", kind: .color),
            TokenField(path: "theme.modes.{mode}.color.warning", label: "Warning", kind: .color),
        ]),
        TokenGroup(id: "type", modeSwitch: false, fields: [
            TokenField(path: "theme.tokens.type.family.sans", label: "Sans family", kind: .select, options: "$fontFamilies"),
            TokenField(path: "theme.tokens.type.family.mono", label: "Mono family", kind: .select, options: "$monoFamilies"),
            TokenField(path: "theme.tokens.type.size.base", label: "Base size", kind: .number, min: 12, max: 20, step: 1, unit: "px"),
            TokenField(path: "theme.tokens.type.weight.semibold", label: "Heading weight", kind: .number, min: 500, max: 800, step: 100),
        ]),
        TokenGroup(id: "radius", modeSwitch: false, fields: [
            TokenField(path: "theme.tokens.radius.sm", label: "Small", kind: .number, min: 0, max: 32, step: 1, unit: "px"),
            TokenField(path: "theme.tokens.radius.md", label: "Medium", kind: .number, min: 0, max: 32, step: 1, unit: "px"),
            TokenField(path: "theme.tokens.radius.lg", label: "Large", kind: .number, min: 0, max: 40, step: 1, unit: "px"),
        ]),
        TokenGroup(id: "spacing", modeSwitch: false, fields: [
            TokenField(path: "theme.tokens.spacing.sm", label: "Small", kind: .number, min: 0, max: 32, step: 1, unit: "px"),
            TokenField(path: "theme.tokens.spacing.md", label: "Medium", kind: .number, min: 0, max: 48, step: 1, unit: "px"),
            TokenField(path: "theme.tokens.spacing.lg", label: "Large", kind: .number, min: 0, max: 64, step: 1, unit: "px"),
        ]),
        TokenGroup(id: "motion", modeSwitch: false, fields: [
            TokenField(path: "theme.tokens.motion.fast", label: "Fast", kind: .number, min: 0, max: 1000, step: 10, unit: "ms"),
            TokenField(path: "theme.tokens.motion.standard", label: "Standard", kind: .number, min: 0, max: 1000, step: 10, unit: "ms"),
            TokenField(path: "theme.tokens.motion.slow", label: "Slow", kind: .number, min: 0, max: 2000, step: 10, unit: "ms"),
        ]),
        TokenGroup(id: "icons", modeSwitch: false, fields: [
            TokenField(path: "icons.style", label: "Style", kind: .select, options: "$iconStyles"),
            TokenField(path: "icons.stroke", label: "Stroke", kind: .number, min: 1, max: 3, step: 0.25),
        ]),
    ]

    /// `specimen` as JSON: `screenHeight`, the component surface, the screens.
    static let specimenJSON = #"{"screenHeight":420,"components":{"version":"1.0","root":{"id":"ds_components","component":"Stack","props":{"gap":"lg"},"children":[{"id":"ds_h","component":"Heading","props":{"text":"Heading","level":"h2"}},{"id":"ds_lead","component":"Text","props":{"text":"Body text in the base size. Muted text sits under it.","variant":"body"}},{"id":"ds_muted","component":"Text","props":{"text":"Muted caption","variant":"muted"}},{"id":"ds_buttons","component":"Toolbar","children":[{"id":"ds_b1","component":"Button","props":{"label":"Primary"}},{"id":"ds_b2","component":"Button","props":{"label":"Secondary","variant":"secondary"}},{"id":"ds_b3","component":"Button","props":{"label":"Outline","variant":"outline"}},{"id":"ds_b4","component":"Button","props":{"label":"Ghost","variant":"ghost"}},{"id":"ds_b5","component":"Button","props":{"label":"Delete","variant":"destructive"}}]},{"id":"ds_badges","component":"Stack","props":{"direction":"horizontal","gap":"sm","align":"center"},"children":[{"id":"ds_bd1","component":"Badge","props":{"text":"Default"}},{"id":"ds_bd2","component":"Badge","props":{"text":"Secondary","variant":"secondary"}},{"id":"ds_bd3","component":"Badge","props":{"text":"Outline","variant":"outline"}},{"id":"ds_ch1","component":"Chip","props":{"label":"Selected","selected":true}},{"id":"ds_ch2","component":"Chip","props":{"label":"Filter"}},{"id":"ds_av","component":"Avatar","props":{"name":"Ada Lovelace","size":"sm"}}]},{"id":"ds_input","component":"Input","props":{"label":"Email","name":"email","value":"ada@example.com"}},{"id":"ds_controls","component":"Stack","props":{"direction":"horizontal","gap":"lg","align":"center"},"children":[{"id":"ds_sw","component":"Switch","props":{"label":"Notifications","name":"notify","checked":true}},{"id":"ds_cb","component":"Checkbox","props":{"label":"Remember me","name":"remember","checked":true}}]},{"id":"ds_seg","component":"Segmented","props":{"items":[{"label":"Day","value":"day"},{"label":"Week","value":"week"},{"label":"Month","value":"month"}],"value":"week"}},{"id":"ds_progress","component":"Progress","props":{"value":64,"label":"Upload"}},{"id":"ds_alert","component":"Alert","props":{"title":"Heads up","message":"Alerts use the info colour.","type":"info"}},{"id":"ds_card","component":"Card","props":{"title":"Card"},"children":[{"id":"ds_r1","component":"Row","props":{"title":"Row title","subtitle":"Subtitle","icon":"inbox","meta":"2m","chevron":"right"}},{"id":"ds_r2","component":"Row","props":{"title":"Another row","subtitle":"With a badge","icon":"star","chevron":"right"},"slots":{"trailing":{"id":"ds_r2b","component":"Badge","props":{"text":"New"}}}}]}]}},"screens":[{"id":"inbox","title":"Inbox","surface":{"version":"1.0","root":{"id":"ds_inbox","component":"Page","props":{"title":"Inbox"},"children":[{"id":"ds_inbox_stats","component":"Grid","props":{"columns":{"base":2}},"children":[{"id":"ds_st1","component":"StatTile","props":{"label":"Open","value":"12","delta":"+2","tone":"primary"}},{"id":"ds_st2","component":"StatTile","props":{"label":"Done","value":"48","tone":"success"}}]},{"id":"ds_inbox_list","component":"List","props":{"divided":true},"children":[{"id":"ds_i1","component":"Row","props":{"title":"Review the onboarding copy","subtitle":"Ada · 5 min ago","icon":"message-circle","meta":"High"}},{"id":"ds_i2","component":"Row","props":{"title":"Dark mode contrast","subtitle":"Grace · 1 h ago","icon":"moon","meta":"Medium"}},{"id":"ds_i3","component":"Row","props":{"title":"Release notes","subtitle":"Linus · yesterday","icon":"file-text","meta":"Low"}}]}]}}},{"id":"settings","title":"Settings","surface":{"version":"1.0","root":{"id":"ds_settings","component":"Page","props":{"title":"Settings"},"children":[{"id":"ds_settings_card","component":"Card","props":{"title":"Profile"},"children":[{"id":"ds_s_name","component":"Input","props":{"label":"Name","name":"name","value":"Ada Lovelace"}},{"id":"ds_s_bio","component":"Textarea","props":{"label":"Bio","name":"bio","value":"Writes the first programs.","rows":2}},{"id":"ds_s_sw","component":"Switch","props":{"label":"Show me as online","name":"online","checked":false}},{"id":"ds_s_actions","component":"FormActions","props":{"submit":"Save","cancel":true}}]}]}}}]}"#

    /// `fontSpecs` as JSON: the `fonts` entry a stamped theme gets per known family.
    static let fontSpecsJSON = #"{"Geist":{"fallback":"ui-sans-serif, system-ui, sans-serif","weights":[400,500,600,700],"source":"host"},"Geist Mono":{"fallback":"ui-monospace, SFMono-Regular, Menlo, monospace","weights":[400,500],"source":"host"},"Inter":{"fallback":"ui-sans-serif, system-ui, sans-serif","weights":[400,500,600,700],"source":"host"},"JetBrains Mono":{"fallback":"ui-monospace, SFMono-Regular, Menlo, Consolas, monospace","source":"host"},"ui-sans-serif":{"fallback":"system-ui, sans-serif","source":"system"},"ui-serif":{"fallback":"Georgia, serif","source":"system"},"ui-monospace":{"fallback":"Menlo, monospace","source":"system"}}"#

    /// `fontFallbacks`: an unknown family's fallback by slot.
    static let fontFallbacks: [String: String] = [
        "sans": "ui-sans-serif, system-ui, sans-serif",
        "mono": "ui-monospace, Menlo, monospace",
    ]
}
