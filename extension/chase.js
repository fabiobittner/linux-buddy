// Lets the arrow run after the pointer, pulled as by a spring.
import Clutter from 'gi://Clutter';

// More eagerness brings the arrow to the pointer sooner. With less calm than 1, it swings past its place
// before it settles. The tryout page changes these, see tests/tryout.
export const SPRING = {eagerness: 9, calm: 0.7};
// Where the arrow rests next to the pointer, as shares of the pointer's size.
export const BESIDE = {right: 0.9, down: 0.4};
// Small steps keep the movement the same at every frame rate.
const STEP_MS = 4;
const LONGEST_FRAME_MS = 100;
// Closer and slower than this counts as arrived, in pixels and pixels per second.
const REST_DISTANCE = 0.5;
const REST_SPEED = 5;

export class Chase {
    /** `getGoal` says where to run. `move` gets each new place, the speed and the distance that is left. */
    constructor(actor, getGoal, move) {
        this._getGoal = getGoal;
        this._move = move;
        this._clock = new Clutter.Timeline({actor, duration: 1000, repeat_count: -1});
        this._clock.connect('new-frame', () => this._tick(this._clock.get_delta()));
    }

    get isRunning() {
        return this._clock.is_playing();
    }

    /** Keeps its speed if it is running already. */
    run(from) {
        if (this._clock.is_playing())
            return;
        this._place = {...from};
        this._speed = {x: 0, y: 0};
        this._clock.start();
    }

    stop() {
        this._clock.stop();
    }

    _tick(milliseconds) {
        const goal = this._getGoal();
        const [place, speed] = [this._place, this._speed];
        const {eagerness, calm} = SPRING;
        for (let left = Math.min(milliseconds, LONGEST_FRAME_MS); left > 0; left -= STEP_MS) {
            const seconds = Math.min(left, STEP_MS) / 1000;
            for (const axis of ['x', 'y']) {
                const pull = eagerness * (goal[axis] - place[axis]);
                speed[axis] += eagerness * (pull - 2 * calm * speed[axis]) * seconds;
                place[axis] += speed[axis] * seconds;
            }
        }
        const hasArrived = Math.hypot(goal.x - place.x, goal.y - place.y) < REST_DISTANCE
            && Math.hypot(speed.x, speed.y) < REST_SPEED;
        if (hasArrived)
            this.stop();
        if (hasArrived)
            this._move(goal.x, goal.y, {x: 0, y: 0}, 0);
        else
            this._move(place.x, place.y, speed, Math.hypot(goal.x - place.x, goal.y - place.y));
    }
}
