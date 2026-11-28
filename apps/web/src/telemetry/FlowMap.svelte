<script lang="ts">
  import type { Conversation } from "@netpulse/api-client";
  import { bytes, protocol } from "./format";
  let {
    conversations,
    onSelect,
    sourceLabel = "Sources",
    destinationLabel = "Destinations",
  }: {
    conversations: Conversation[];
    onSelect: (address: string) => void;
    sourceLabel?: string;
    destinationLabel?: string;
  } = $props();
  let sources = $derived(
    [...new Set(conversations.map((c) => c.src))].slice(0, 8),
  );
  let destinations = $derived(
    [...new Set(conversations.map((c) => c.dst))].slice(0, 8),
  );
  let links = $derived(
    conversations.filter(
      (c) => sources.includes(c.src) && destinations.includes(c.dst),
    ),
  );
  let height = $derived(
    Math.max(sources.length, destinations.length, 2) * 47 + 50,
  );
  let maximum = $derived(
    Math.max(
      1,
      ...links.map((c) => c.reported_bytes + c.estimated_sample_bytes),
    ),
  );
  const y = (index: number) => 55 + index * 47;
</script>

<svg
  viewBox={`0 0 1000 ${height}`}
  class="flow-map"
  role="img"
  aria-label="Observed network communications"
>
  <defs>
    <marker
      id="flow-direction"
      markerWidth="6"
      markerHeight="6"
      refX="5"
      refY="3"
      orient="auto"
      markerUnits="userSpaceOnUse"
    >
      <path d="M0,0 L6,3 L0,6" fill="currentColor" />
    </marker>
  </defs>
  <text x="18" y="22" class="map-caption">{sourceLabel}</text><text
    x="982"
    y="22"
    text-anchor="end"
    class="map-caption"
  >
    {destinationLabel}
  </text>
  {#each links as link}<path
      d={`M265 ${y(sources.indexOf(link.src))} C 465 ${y(sources.indexOf(link.src))}, 535 ${y(destinations.indexOf(link.dst))}, 735 ${y(destinations.indexOf(link.dst))}`}
      class:sample-link={link.estimated_sample_bytes > 0}
      class="flow-path"
      stroke-width={1 +
        (6 * Math.log1p(link.reported_bytes + link.estimated_sample_bytes)) /
          Math.log1p(maximum)}
      marker-end="url(#flow-direction)"
    >
      <title>
        {link.src} → {link.dst} · {protocol(link.protocol)} · {bytes(
          link.reported_bytes,
        )} / {bytes(link.estimated_sample_bytes)}
      </title>
    </path>{/each}
  {#each sources as address, index}<g
      role="button"
      tabindex="0"
      aria-label={address}
      onclick={() => onSelect(address)}
      onkeydown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onSelect(address);
        }
      }}
      class="flow-node"
    >
      <rect x="12" y={y(index) - 15} width="253" height="30" rx="5" /><circle
        cx="26"
        cy={y(index)}
        r="3"
      /><text x="39" y={y(index) + 4}>
        {address.length > 29 ? address.slice(0, 26) + "…" : address}
      </text>
    </g>{/each}
  {#each destinations as address, index}<g
      role="button"
      tabindex="0"
      aria-label={address}
      onclick={() => onSelect(address)}
      onkeydown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onSelect(address);
        }
      }}
      class="flow-node"
    >
      <rect x="735" y={y(index) - 15} width="253" height="30" rx="5" /><circle
        cx="974"
        cy={y(index)}
        r="3"
      /><text x="960" y={y(index) + 4} text-anchor="end">
        {address.length > 29 ? address.slice(0, 26) + "…" : address}
      </text>
    </g>{/each}
</svg>
