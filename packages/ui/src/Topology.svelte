<script lang="ts">
  import { onMount } from "svelte";
  import cytoscape from "cytoscape";
  let {
    devices,
    gateway,
    localIp,
    onSelect,
  }: {
    devices: { ip: string; name: string | null; status: string }[];
    gateway: string | null;
    localIp: string | null;
    onSelect: (ip: string) => void;
  } = $props();
  let container: HTMLDivElement;
  let cy: cytoscape.Core;
  let ready = $state(false);
  function render() {
    if (!cy) return;
    const nodes: cytoscape.ElementDefinition[] = [
      {
        data: {
          id: "local",
          label: `This host\n${localIp ?? "Address unavailable"}`,
          color: "#25c9a3",
        },
      },
    ];
    const edges: cytoscape.ElementDefinition[] = [];
    if (gateway) {
      nodes.push({
        data: {
          id: "gateway",
          ip: gateway,
          label: `Gateway\n${gateway}`,
          color: "#7e9fff",
        },
      });
      edges.push({
        data: {
          id: "route",
          source: "local",
          target: "gateway",
          confirmed: true,
        },
      });
    }
    for (const d of devices.filter(
      (d) => d.ip !== gateway && d.ip !== localIp,
    )) {
      nodes.push({
        data: {
          id: "device-" + d.ip,
          ip: d.ip,
          label: `${d.name ?? "Known neighbor"}\n${d.ip}`,
          color:
            d.status === "online"
              ? "#25c9a3"
              : d.status === "offline"
                ? "#ec7a7a"
                : "#84919c",
        },
      });
      edges.push({
        data: {
          id: "edge-" + d.ip,
          source: "local",
          target: "device-" + d.ip,
          confirmed: false,
        },
      });
    }
    cy.elements().remove();
    cy.add([...nodes, ...edges]);
    cy.layout({ name: "concentric", animate: false, minNodeSpacing: 65 }).run();
    cy.fit(undefined, 60);
  }
  onMount(() => {
    cy = cytoscape({
      container,
      style: [
        {
          selector: "node",
          style: {
            label: "data(label)",
            "background-color": "data(color)",
            width: 22,
            height: 22,
            color: "#98a7b0",
            "font-size": 12,
            "text-valign": "bottom",
            "text-margin-y": 12,
            "text-wrap": "wrap",
          },
        },
        {
          selector: "edge",
          style: {
            width: 1.5,
            "line-color": "#57646c",
            "line-style": "dashed",
            "curve-style": "bezier",
          },
        },
        {
          selector: "edge[?confirmed]",
          style: { "line-style": "solid", "line-color": "#7e9fff" },
        },
        {
          selector: ":selected",
          style: { "border-color": "#fff", "border-width": 3 },
        },
      ],
      minZoom: 0.2,
      maxZoom: 3,
    });
    cy.on("tap", "node", (e) => {
      const ip = e.target.data("ip");
      if (ip) onSelect(ip);
    });
    ready = true;
    render();
    const observer = new ResizeObserver(() => cy.resize());
    observer.observe(container);
    return () => {
      observer.disconnect();
      cy.destroy();
    };
  });
  $effect(() => {
    devices;
    gateway;
    localIp;
    if (ready) render();
  });
</script>

<div class="topology-controls">
  <button onclick={() => cy?.zoom(cy.zoom() * 1.2)} aria-label="Zoom in">
    +
  </button><button
    onclick={() => cy?.zoom(cy.zoom() / 1.2)}
    aria-label="Zoom out"
  >
    −
  </button><button onclick={() => cy?.fit(undefined, 60)}>Fit</button>
</div>
<div
  class="topology-canvas"
  bind:this={container}
  role="img"
  aria-label="Logical network map. Solid line: OS default route. Dashed lines: neighbor relationships, physical connections unverified."
></div>
