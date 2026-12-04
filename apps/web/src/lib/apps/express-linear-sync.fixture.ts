// #VAPP-340: test data for the `exponential` port on format 7 hosts.

/** A format 6 package shaped like prod's linear-sync: one action, one Exponential call. */
export const LINEAR_SYNC_6 = {
  formatVersion: 6,
  id: `acme.linear-sync`,
  name: `Linear sync`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`,
  templates: {},
  functions: [`records_*`, `exponential_sessions_send`, `exponential_issues_list`],
  records: { run: { schema: { type: `object`, properties: { device: { type: `string` } } } } },
  actions: {
    start: {
      params: { type: `object`, required: [`device`], properties: { device: { type: `string` } } },
      steps: [
        { records_upsert: { kind: `run`, data: { device: `params.device` } } },
        { call: `exponential_sessions_send`, args: { deviceId: `params.device`, text: `'Sync Linear now'` } },
        { call: `harness_toast`, args: { message: `'Started'` } },
      ],
    },
    count: {
      params: { type: `object`, properties: {} },
      steps: [
        { call: `exponential_issues_list`, args: { search: `'sync'`, limit: 5 }, result: `found` },
        { call: `exponential_issues_list`, args: { search: `'linear'`, limit: 5 }, result: `again` },
        { call: `harness_toast`, args: { message: `'Counted'` } },
      ],
    },
  },
}
