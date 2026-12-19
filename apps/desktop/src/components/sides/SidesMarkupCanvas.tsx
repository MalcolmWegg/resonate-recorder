import { useEffect, useRef } from 'react';

export type MarkupTool = 'read' | 'pen' | 'highlighter';

export interface MarkupStroke {
  tool: 'pen' | 'highlighter';
  color: string;
  width: number;
  points: Array<{ x: number; y: number }>;
}

interface SidesMarkupCanvasProps {
  tool: MarkupTool;
  penColor: string;
  strokes: MarkupStroke[];
  onAddStroke: (stroke: MarkupStroke) => void;
}

/** Q90: Pen / Apple Pencil / Touch markup overlay for Digital Script Page. */
export function SidesMarkupCanvas({
  tool,
  penColor,
  strokes,
  onAddStroke,
}: SidesMarkupCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const activeStrokeRef = useRef<MarkupStroke | null>(null);

  const redraw = (extra?: MarkupStroke | null) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx || typeof ctx.clearRect !== 'function') return;
    ctx.clearRect(0, 0, canvas.width, canvas.height);

    const all = extra ? [...strokes, extra] : strokes;
    for (const s of all) {
      if (s.points.length < 2) continue;
      ctx.save();
      ctx.beginPath();
      ctx.strokeStyle = s.color;
      ctx.lineWidth = s.width;
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      ctx.globalAlpha = s.tool === 'highlighter' ? 0.32 : 0.92;
      ctx.moveTo(s.points[0].x * canvas.width, s.points[0].y * canvas.height);
      for (let i = 1; i < s.points.length; i += 1) {
        ctx.lineTo(s.points[i].x * canvas.width, s.points[i].y * canvas.height);
      }
      ctx.stroke();
      ctx.restore();
    }
  };

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const syncSize = () => {
      const rect = canvas.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        canvas.width = Math.round(rect.width);
        canvas.height = Math.round(rect.height);
      }
      redraw(activeStrokeRef.current);
    };
    syncSize();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncSize) : null;
    ro?.observe(canvas);
    return () => ro?.disconnect();
  }, [strokes]);

  const toNorm = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return {
      x: rect.width > 0 ? (e.clientX - rect.left) / rect.width : 0,
      y: rect.height > 0 ? (e.clientY - rect.top) / rect.height : 0,
    };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (tool === 'read') return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    const stroke: MarkupStroke = {
      tool,
      color: tool === 'highlighter' ? '#FFEB3B' : penColor,
      width: tool === 'highlighter' ? 14 : 2.5,
      points: [toNorm(e)],
    };
    activeStrokeRef.current = stroke;
    redraw(stroke);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const cur = activeStrokeRef.current;
    if (!cur) return;
    cur.points.push(toNorm(e));
    redraw(cur);
  };

  const finishStroke = () => {
    const cur = activeStrokeRef.current;
    if (!cur) return;
    activeStrokeRef.current = null;
    if (cur.points.length >= 2) {
      onAddStroke(cur);
    } else {
      redraw(null);
    }
  };

  return (
    <canvas
      ref={canvasRef}
      aria-label="Sides Pen Markup Layer"
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={finishStroke}
      onPointerCancel={finishStroke}
      className={`absolute inset-0 w-full h-full z-10 ${
        tool === 'read' ? 'pointer-events-none' : 'pointer-events-auto cursor-crosshair touch-none'
      }`}
    />
  );
}
