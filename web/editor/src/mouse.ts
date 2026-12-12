export interface CanvasRect {
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
}

export interface CanvasMousePosition {
  readonly x: number;
  readonly y: number;
}

export interface MouseState {
  readonly x: number;
  readonly y: number;
  readonly pressed: boolean;
}

export interface MouseSink {
  readonly width: number;
  readonly height: number;
  setMouse(x: number, y: number, pressed: boolean): void;
}

/**
 * Map a viewport/client pointer coordinate to canvas pixels
 * (`0..=canvasWidth`, `0..=canvasHeight`) with top-left origin and Y down.
 * Coordinates outside the canvas rect are clamped to the canvas edges.
 */
export function mapClientToCanvas(
  clientX: number,
  clientY: number,
  rect: CanvasRect,
  canvasWidth: number,
  canvasHeight: number,
): CanvasMousePosition | null {
  if (
    !Number.isFinite(clientX) ||
    !Number.isFinite(clientY) ||
    rect.width <= 0 ||
    rect.height <= 0 ||
    canvasWidth <= 0 ||
    canvasHeight <= 0
  ) {
    return null;
  }
  const nx = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
  const ny = Math.min(1, Math.max(0, (clientY - rect.top) / rect.height));
  return {
    x: nx * canvasWidth,
    y: ny * canvasHeight,
  };
}

/** Clamp a remembered canvas coordinate into the target canvas dimensions. */
export function clampToCanvas(
  pos: CanvasMousePosition,
  canvasWidth: number,
  canvasHeight: number,
): CanvasMousePosition {
  return {
    x: Math.min(canvasWidth, Math.max(0, pos.x)),
    y: Math.min(canvasHeight, Math.max(0, pos.y)),
  };
}

/**
 * UI-side tracker for the last known canvas mouse position.
 *
 * Returns `null` until the pointer has interacted with the canvas so sketches
 * keep `(0, 0)` on initial load, and combines the remembered position with the
 * live pressed state whenever a sketch restarts or swaps runners.
 */
export class CanvasMouseTracker {
  private lastPos: CanvasMousePosition | null = null;

  get lastPosition(): CanvasMousePosition | null {
    return this.lastPos ? { x: this.lastPos.x, y: this.lastPos.y } : null;
  }

  recordFromClient(
    clientX: number,
    clientY: number,
    rect: CanvasRect,
    canvasWidth: number,
    canvasHeight: number,
  ): CanvasMousePosition | null {
    const pos = mapClientToCanvas(clientX, clientY, rect, canvasWidth, canvasHeight);
    if (!pos) return null;
    this.lastPos = pos;
    return pos;
  }

  currentState(
    canvasWidth: number,
    canvasHeight: number,
    pressed: boolean,
  ): MouseState | null {
    if (!this.lastPos) return null;
    const clamped = clampToCanvas(this.lastPos, canvasWidth, canvasHeight);
    return { x: clamped.x, y: clamped.y, pressed };
  }

  applyTo(target: MouseSink, pressed: boolean): boolean {
    const state = this.currentState(target.width, target.height, pressed);
    if (!state) return false;
    target.setMouse(state.x, state.y, state.pressed);
    return true;
  }
}
