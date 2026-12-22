import { useEffect, useMemo, useRef, useState } from "react"
import { PushPinIcon, XIcon } from "@phosphor-icons/react"
import type { Theme } from "./appearance"
import { money, type Point } from "./data"

type ChartPoint = Point & { start?: string }
const chartModes = [
  { label: "Compare", keys: ["salesPaise", "purchasesPaise"] },
  { label: "Sales", keys: ["salesPaise"] },
  { label: "Purchases", keys: ["purchasesPaise"] },
] as const
type ChartKey = typeof chartModes[number]["keys"][number]
const seriesLabels = { salesPaise: "Sales", purchasesPaise: "Purchases" }

function chartPoints(points: Point[]): ChartPoint[] {
  if (points.length <= 8) return points
  const buckets = new Map<number, ChartPoint>()
  for (const point of points) {
    const bucket = Math.floor((Number(point.date.slice(-2)) - 1) / 5)
    const existing = buckets.get(bucket)
    buckets.set(bucket, { start: existing?.start ?? point.date, date: point.date, salesPaise: point.salesPaise + (existing?.salesPaise ?? 0), purchasesPaise: point.purchasesPaise + (existing?.purchasesPaise ?? 0) })
  }
  return [...buckets.values()]
}

const shortDay = new Intl.DateTimeFormat("en-IN", { timeZone: "UTC", day: "2-digit", month: "short" })
function pointLabel(point: ChartPoint) {
  return point.start && point.start !== point.date
    ? shortDay.formatRange(new Date(point.start), new Date(point.date))
    : shortDay.format(new Date(point.date))
}

const plotLeft = 52
const plotRight = 20
const tooltipWidth = 192
function plotX(index: number, width: number, count: number) {
  return count === 1 ? (plotLeft + width - plotRight) / 2 : plotLeft + (width - plotLeft - plotRight) * index / (count - 1)
}

function compactMoney(paise: number) {
  const amount = Math.abs(paise / 100)
  const sign = paise < 0 ? "−" : ""
  if (amount >= 100_000) return `${sign}₹${Number((amount / 100_000).toFixed(1))}L`
  if (amount >= 1000) return `${sign}₹${Number((amount / 1000).toFixed(1))}k`
  return money(paise)
}

export function LedgerChart({ points, theme }: { points: Point[]; theme: Theme }) {
  const series = useMemo(() => chartPoints(points), [points])
  const canvas = useRef<HTMLCanvasElement>(null)
  const [mode, setMode] = useState<typeof chartModes[number]>(chartModes[0])
  const [active, setActive] = useState<number | null>(null)
  const [pinned, setPinned] = useState<number | null>(null)
  const [width, setWidth] = useState(0)
  const selected = pinned ?? active
  const hovered = selected === null ? undefined : series[selected]

  function pointIndex(offset: number, plotWidth: number) {
    const nearest = Math.round((offset - plotLeft) / Math.max(1, plotWidth - plotLeft - plotRight) * (series.length - 1))
    return Math.max(0, Math.min(series.length - 1, nearest))
  }

  useEffect(() => {
    const element = canvas.current
    const ctx = element?.getContext("2d")
    if (!element || !ctx || !series.length) return
    const style = getComputedStyle(element)
    const palette = {
      sales: style.getPropertyValue("--chart-sales").trim(),
      purchases: style.getPropertyValue("--chart-purchases").trim(),
      fill: style.getPropertyValue("--chart-fill").trim(),
      guide: style.getPropertyValue("--strong-line").trim(),
      grid: style.getPropertyValue("--soft-line").trim(),
      label: style.getPropertyValue("--muted").trim(),
      surface: style.getPropertyValue("--surface").trim(),
    }
    const values = series.flatMap((point) => mode.keys.map((key) => point[key]))
    const greatest = Math.max(100, ...values)
    const least = Math.min(0, ...values)
    const roughStep = (greatest - least) / 5
    const power = 10 ** Math.floor(Math.log10(roughStep))
    const step = ([1, 2, 2.5, 5, 10].find((candidate) => candidate * power >= roughStep) ?? 10) * power
    const high = Math.ceil(greatest / step) * step
    const low = Math.floor(least / step) * step
    function draw() {
      if (!element || !ctx) return
      const width = element.clientWidth
      setWidth(width)
      const height = element.clientHeight
      const ratio = window.devicePixelRatio || 1
      element.width = width * ratio
      element.height = height * ratio
      ctx.scale(ratio, ratio)
      const left = plotLeft, right = width - plotRight, top = 12, bottom = height - 30
      const position = (index: number) => plotX(index, width, series.length)
      const y = (value: number) => top + (bottom - top) * (high - value) / (high - low)
      ctx.font = '11px "Instrument Sans Variable", "Segoe UI", sans-serif'
      ctx.textBaseline = "middle"
      ctx.textAlign = "right"
      for (let tick = low; tick <= high; tick += step) {
        const gridY = Math.round(y(tick)) + 0.5
        ctx.strokeStyle = tick === 0 ? palette.guide : palette.grid
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.moveTo(left, gridY)
        ctx.lineTo(right, gridY)
        ctx.stroke()
        ctx.fillStyle = palette.label
        ctx.fillText(compactMoney(tick), left - 12, gridY)
      }
      series.forEach((point, index) => {
        if (width < 470 && series.length > 5 && index % 2 && index !== series.length - 1) return
        ctx.textAlign = index === series.length - 1 && series.length > 1 ? "right" : index === 0 && series.length > 1 ? "left" : "center"
        ctx.fillStyle = palette.label
        ctx.fillText(shortDay.format(new Date(point.date)), position(index), bottom + 20)
      })

      function drawSeries(key: ChartKey) {
        if (!ctx) return
        const sales = key === "salesPaise"
        const shade = sales ? palette.sales : palette.purchases
        const first = series[0]
        function curve() {
          if (!ctx) return
          ctx.moveTo(position(0), y(first[key]))
          for (let index = 1; index < series.length; index++) {
            const middle = (position(index - 1) + position(index)) / 2
            ctx.bezierCurveTo(middle, y(series[index - 1][key]), middle, y(series[index][key]), position(index), y(series[index][key]))
          }
        }
        if (sales && series.length > 1) {
          ctx.beginPath()
          curve()
          ctx.lineTo(position(series.length - 1), y(0))
          ctx.lineTo(position(0), y(0))
          ctx.closePath()
          ctx.fillStyle = palette.fill
          ctx.fill()
        }
        ctx.beginPath()
        curve()
        ctx.strokeStyle = shade
        ctx.lineWidth = sales ? 2.6 : 2
        ctx.setLineDash(sales ? [] : [4, 4])
        ctx.stroke()
        ctx.setLineDash([])
        function drawPoint(index: number, radius: number) {
          if (!ctx) return
          ctx.beginPath()
          ctx.arc(position(index), y(series[index][key]), radius, 0, Math.PI * 2)
          ctx.fillStyle = shade
          ctx.fill()
          ctx.strokeStyle = palette.surface
          ctx.lineWidth = 1.3
          ctx.stroke()
        }
        series.forEach((_, index) => drawPoint(index, index === selected ? 4.6 : 2.8))
      }

      mode.keys.forEach(drawSeries)
      if (hovered && selected !== null) {
        ctx.beginPath()
        ctx.moveTo(position(selected), top)
        ctx.lineTo(position(selected), bottom)
        ctx.strokeStyle = palette.guide
        ctx.lineWidth = 1
        ctx.setLineDash([3, 4])
        ctx.stroke()
        ctx.setLineDash([])
      }
    }
    const observer = new ResizeObserver(draw)
    observer.observe(element)
    draw()
    document.fonts.addEventListener("loadingdone", draw)
    return () => {
      observer.disconnect()
      document.fonts.removeEventListener("loadingdone", draw)
    }
  }, [selected, hovered, series, theme, mode])

  const selectedX = selected === null ? 0 : plotX(selected, width, series.length)
  const tooltipLeft = Math.max(0, Math.min(width - tooltipWidth, selectedX > width / 2 ? selectedX - tooltipWidth - 10 : selectedX + 10))
  const chartStatus = hovered ? [pointLabel(hovered), ...mode.keys.map((key) => `${seriesLabels[key]} ${money(hovered[key])}`), ...(pinned !== null ? ["Pinned"] : [])].join(", ") : ""
  function togglePin(index: number) {
    setActive(index)
    setPinned(pinned === index ? null : index)
  }

  return <section className="panel trend-panel">
    <div className="panel-head trend-head">
      <div><h2>Sales &amp; purchases</h2><p>Net value before GST</p></div>
      {series.length > 0 && <div className="chart-switch" role="group" aria-label="Chart series">
        {chartModes.map((option) => <button key={option.label} type="button" aria-pressed={mode === option} onClick={() => setMode(option)}>{option.label}</button>)}
      </div>}
    </div>
    {!series.length ? <div className="chart-empty">Your sales and purchases will appear here</div> : <>
      <div className="chart-content">
        <canvas className="chart-canvas" ref={canvas} tabIndex={0} role="img" aria-label="Sales and purchase trend. Use the arrow keys to inspect points, Enter to pin, and Escape to clear."
          onPointerLeave={() => setActive(null)}
          onPointerMove={(event) => {
            const box = event.currentTarget.getBoundingClientRect()
            if (pinned === null) setActive(pointIndex(event.clientX - box.left, box.width))
          }}
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect()
            togglePin(pointIndex(event.clientX - box.left, box.width))
          }}
          onBlur={() => setActive(null)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              setPinned(null)
              setActive(null)
              return
            }
            if (event.key === "Enter" || event.key === " ") {
              event.preventDefault()
              togglePin(selected ?? 0)
              return
            }
            if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return
            event.preventDefault()
            const direction = event.key === "ArrowLeft" ? -1 : 1
            const startingIndex = direction === -1 ? series.length : -1
            const next = Math.max(0, Math.min(series.length - 1, (selected ?? startingIndex) + direction))
            if (pinned === null) setActive(next)
            else setPinned(next)
          }} />
        {hovered && <div className={pinned === null ? "chart-tooltip" : "chart-tooltip pinned"} style={{ left: tooltipLeft }}>
          <div className="chart-tooltip-head">
            <strong>{pointLabel(hovered)}</strong>
            {pinned !== null && <button className="icon-button" type="button" aria-label="Clear pinned chart point" onClick={() => {
              setPinned(null)
              setActive(null)
              canvas.current?.focus()
            }}><XIcon /></button>}
          </div>
          <dl>{mode.keys.map((key) => <div key={key}><dt><i className={key} />{seriesLabels[key]}</dt><dd>{money(hovered[key])}</dd></div>)}</dl>
        </div>}
        <div className="sr-only" role="status">{chartStatus}</div>
      </div>
      <div className="chart-foot">
        <div className="chart-legend">{mode.keys.map((key) => <span key={key}><i className={key} />{seriesLabels[key]}</span>)}</div>
        <span className="chart-hint"><PushPinIcon />{pinned === null ? "Select a point to pin it" : "Point pinned"}</span>
      </div>
    </>}
  </section>
}
