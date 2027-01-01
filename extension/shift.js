// Finds out how far a page has moved between two pictures of the same strip of a window.

/** A strip is this many cells wide and as high as the window. Each cell holds a brightness out of 255. */
export const CELLS = 16;
// From one row to the next. Only such rows, the edges, show a movement up or down.
const MIN_EDGE = 8;
// Mean difference of two rows that show the same. Pages rarely move by parts of a pixel.
const SAME = 2;
const ALIKE = 6;
// How many edges are compared, and how far around the expected place the page is looked for first.
const MAX_SAMPLES = 300;
const NEAR = 160;
const MIN_ROWS = 15;
// Shares of the edges that have to be found again.
const MIN_NEAR = 0.85;
const MIN_FOUND = 0.75;

const rowsOf = cells => cells.length / CELLS;

/** So many of them, evenly spread. */
function pick(rows, count) {
    const step = Math.max(1, rows.length / count);
    return Array.from({length: Math.min(rows.length, count)}, (_, i) => rows[Math.floor(i * step)]);
}

function sumOf(cells, row) {
    let sum = 0;
    for (let i = row * CELLS; i < (row + 1) * CELLS; i++)
        sum += cells[i];
    return sum;
}

function isAlike(before, row, after, other, limit) {
    const most = limit * CELLS;
    let sum = 0;
    for (let i = row * CELLS, k = other * CELLS, end = i + CELLS; i < end; i++, k++) {
        sum += Math.abs(before[i] - after[k]);
        if (sum > most)
            return false;
    }
    return true;
}

export function edgesOf(cells) {
    const edges = [];
    for (let row = 1; row < rowsOf(cells); row++) {
        for (let i = row * CELLS; i < (row + 1) * CELLS; i++) {
            if (Math.abs(cells[i] - cells[i - CELLS]) >= MIN_EDGE) {
                edges.push(row);
                break;
            }
        }
    }
    return edges;
}

export class Comparison {
    /** Each picture comes with its `cells` and their `edges`. Both have the same size. */
    constructor({cells: before, edges}, {cells: after, edges: edgesAfter}) {
        this._before = before;
        this._after = after;
        this._edges = edges;
        this._edgesAfter = edgesAfter;
        this._hasChanged = new Uint8Array(rowsOf(before));
        /** The part of the window that has changed. What lies around it, such as a tool bar, stays in place. */
        this.top = Infinity;
        this.bottom = 0;
        for (let row = 0; row < this._hasChanged.length; row++) {
            if (isAlike(before, row, after, row, SAME))
                continue;
            this._hasChanged[row] = 1;
            this.top = Math.min(this.top, row);
            this.bottom = row + 1;
        }
    }

    /** How much between these rows is where it was, from 0 to 1, or null if nothing is there. */
    stillShare(top = 0, bottom = Infinity) {
        const edges = this._edges.filter(row => row >= top && row < bottom);
        return edges.length ? edges.filter(row => !this._hasChanged[row]).length / edges.length : null;
    }

    /**
     * How many rows the changed part has moved down, or null if it shows something else now.
     * With `isNear`, it has to be close to the `guess`.
     */
    findShift(guess, isNear = false) {
        const rows = pick(this._edges.filter(row => this._hasChanged[row]), MAX_SAMPLES);
        let near = null;
        let best = null;
        this._countShifts(rows).forEach((found, i) => {
            if (found < MIN_ROWS)
                return;
            const shift = i - this._hasChanged.length;
            const visible = rows.filter(row => row + shift >= this.top && row + shift < this.bottom).length;
            const score = 2 * found - visible;
            if (found >= MIN_NEAR * visible && Math.abs(shift - guess) <= NEAR && score > (near?.score ?? 0))
                near = {shift, score};
            if (found >= MIN_FOUND * visible && score > (best?.score ?? 0))
                best = {shift, score};
        });
        return (near ?? (isNear ? null : best))?.shift ?? null;
    }

    /** How many of the rows are found again at each shift, starting with the largest one up. */
    _countShifts(rows) {
        const counts = new Uint16Array(2 * this._hasChanged.length);
        // Sorted by brightness, so that each row is only compared with the few that are about as bright.
        const others = this._edgesAfter.filter(row => row >= this.top && row < this.bottom)
            .map(row => ({row, sum: sumOf(this._after, row)})).sort((a, b) => a.sum - b.sum);
        for (const row of rows) {
            const sum = sumOf(this._before, row);
            let [low, high] = [0, others.length];
            while (low < high) {
                const middle = (low + high) >> 1;
                if (others[middle].sum < sum - ALIKE * CELLS)
                    low = middle + 1;
                else
                    high = middle;
            }
            for (let i = low; i < others.length && others[i].sum <= sum + ALIKE * CELLS; i++) {
                if (isAlike(this._before, row, this._after, others[i].row, ALIKE))
                    counts[others[i].row - row + this._hasChanged.length]++;
            }
        }
        return counts;
    }
}
