/* The SDK's Apps module: a group under SDK, apart from the mobile apps. */
const EXPRESS = `/docs/sdk/apps/express`

export const EAPPS = {
  label: `Apps`,
  collapsed: true,
  items: [
    { label: `Overview`, link: `/docs/sdk/apps/` },
    { label: `Build an app`, link: `/docs/sdk/apps/build/` },
    { label: `Package reference`, link: `/docs/sdk/apps/reference/` },
    {
      /* #VAPP-320: App Express (format 7), docs/spec/apps.md Part I. */
      label: `App Express`,
      collapsed: true,
      items: [
        { label: `Overview`, link: `${EXPRESS}/` },
        { label: `Tutorial: an invoicing app`, link: `${EXPRESS}/tutorial/` },
        { label: `Language reference`, link: `${EXPRESS}/language/` },
        { label: `Expressions (CEL)`, link: `${EXPRESS}/cel/` },
        { label: `Ports and permissions`, link: `${EXPRESS}/ports/` },
        { label: `Packages`, link: `${EXPRESS}/packages/` },
        { label: `Catalogs and themes`, link: `${EXPRESS}/catalogs/` },
        { label: `Security model`, link: `${EXPRESS}/security/` },
        { label: `Native ports`, link: `${EXPRESS}/host-ports/` },
      ],
    },
  ],
}
