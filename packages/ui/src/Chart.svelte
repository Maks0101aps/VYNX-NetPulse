<script lang="ts">
  import { onMount } from "svelte";
  import uPlot from "uplot";
  import "uplot/dist/uPlot.min.css";
  let {
    samples,
    latency = false,
    empty = "Waiting for measurements",
    light = false,
    valueUnit = "Mbps",
    seriesLabels = ["Download", "Upload"],
    chartLabel,
    missing = "Unavailable",
    percentMax = 100,
  }: {
    samples: {
      timestamp: number;
      download: number | null;
      upload: number | null;
      latency: number | null;
    }[];
    latency?: boolean;
    empty?: string;
    light?: boolean;
    valueUnit?: "Mbps" | "bytes" | "percent";
    chartLabel?: string;
    missing?: string;
    percentMax?: number;
    seriesLabels?: [string, string];
  } = $props();
  let element: HTMLDivElement;
  let plot: uPlot | undefined;
  let tooltip: HTMLDivElement;
  let ready = $state(false);
  let zoomed = false;
  const scaled = (v: number) => (valueUnit === "Mbps" ? (v * 8) / 1e6 : v);
  const formatBytes = (v: number) => {
    const index =
      v > 0 ? Math.min(4, Math.floor(Math.log(v) / Math.log(1024))) : 0;
    return `${(v / 1024 ** index).toFixed(index ? 1 : 0)} ${["B", "KiB", "MiB", "GiB", "TiB"][index]}`;
  };
  const value = (v: number | null | undefined) =>
    v == null
      ? missing
      : latency
        ? `${v.toFixed(1)} ms`
        : valueUnit === "bytes"
          ? formatBytes(v)
          : valueUnit === "percent"
            ? `${v.toFixed(1)}%`
            : `${scaled(v).toFixed(3)} Mbps`;
  const data = (): uPlot.AlignedData => [
    samples.map((s) => s.timestamp),
    ...(latency
      ? [samples.map((s) => s.latency)]
      : [
          samples.map((s) => (s.download == null ? null : scaled(s.download))),
          samples.map((s) => (s.upload == null ? null : scaled(s.upload))),
        ]),
  ];
  onMount(() => {
    plot = new uPlot(
      {
        width: element.clientWidth || 600,
        height: 230,
        pxAlign: 1,
        legend: { show: false },
        cursor: { drag: { x: true, y: false } },
        padding: [12, 18, 0, 0],
        scales: {
          x: {
            time: true,
            range: (_u, min, max) => {
              const first = samples[0]?.timestamp;
              const last = samples[samples.length - 1]?.timestamp;
              if (first != null && first === last)
                return [first - 30, first + 30];
              if (Number.isFinite(min) && Number.isFinite(max))
                return max > min ? [min, max] : [min - 30, max + 30];
              const current = Date.now() / 1000;
              return [current - 60, current];
            },
          },
          y: {
            range: (_u, min, max) =>
              valueUnit === "percent" && !latency
                ? [0, Math.max(100, percentMax)]
                : [
                    Math.min(0, min),
                    Math.max(
                      latency || valueUnit === "bytes" ? 1 : 0.001,
                      max * 1.15,
                    ),
                  ],
          },
        },
        axes: [
          {
            stroke: light ? "#66727b" : "#7c8992",
            grid: { show: false },
            ticks: { show: false },
            font: "11px system-ui",
            size: 35,
          },
          {
            stroke: light ? "#66727b" : "#7c8992",
            grid: { stroke: light ? "#e3e8e9" : "#252c31", width: 1 },
            ticks: { show: false },
            font: "11px system-ui",
            size: 52,
            values: (_u, vals) =>
              vals.map((v) =>
                valueUnit === "bytes" && !latency
                  ? formatBytes(v)
                  : `${v.toFixed(!latency && valueUnit === "Mbps" && Math.abs(v) < 1 ? 3 : 1)}${latency ? " ms" : valueUnit === "percent" ? "%" : ""}`,
              ),
          },
        ],
        series: [
          {},
          {
            label: latency ? "Latency" : seriesLabels[0],
            stroke: "#25c9a3",
            fill: "rgba(37,201,163,0.07)",
            width: 2,
            spanGaps: false,
          },
          ...(latency
            ? []
            : [
                {
                  label: seriesLabels[1],
                  stroke: "#7e9fff",
                  width: 1.5,
                  spanGaps: false,
                },
              ]),
        ],
        hooks: {
          setSelect: [
            (u) => {
              if (u.select.width > 0) zoomed = true;
            },
          ],
          setCursor: [
            (u) => {
              const idx = u.cursor.idx;
              if (idx == null || !samples[idx]) {
                tooltip.hidden = true;
                return;
              }
              tooltip.hidden = false;
              tooltip.style.left = `${Math.min(u.cursor.left ?? 0, element.clientWidth - 210)}px`;
              tooltip.textContent =
                new Date(samples[idx].timestamp * 1000).toLocaleTimeString() +
                " · " +
                value(latency ? samples[idx].latency : samples[idx].download) +
                (latency ? "" : " / " + value(samples[idx].upload));
            },
          ],
        },
      },
      data(),
      element,
    );
    const resetZoom = () => {
      zoomed = false;
    };
    element.addEventListener("dblclick", resetZoom);
    ready = true;
    const observer = new ResizeObserver(() =>
      plot?.setSize({ width: element.clientWidth || 600, height: 230 }),
    );
    observer.observe(element);
    return () => {
      element.removeEventListener("dblclick", resetZoom);
      observer.disconnect();
      plot?.destroy();
    };
  });
  $effect(() => {
    samples;
    if (ready) plot?.setData(data(), !zoomed);
  });
</script>

<div
  class="chart-wrap"
  aria-label={chartLabel ??
    (latency ? "Latency history chart" : "Traffic history chart")}
>
  <div bind:this={element}></div>
  <div class="chart-tooltip" bind:this={tooltip} hidden></div>
  {#if !samples.some( (s) => (latency ? s.latency != null : s.download != null || s.upload != null) )}<div
      class="chart-empty"
    >
      {empty}
    </div>{/if}
</div>
