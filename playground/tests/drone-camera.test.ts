import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  droneAnchorShiftM,
  droneCameraShowing,
  droneViewHeightM,
  droneViewScaleM,
  type DroneCamera,
} from "../src/drone-camera.ts";

const camera = { heightM: 1000, fieldOfViewDegrees: 30 };

function assertClose(actual: number, expected: number): void {
  assert.ok(Math.abs(actual - expected) <= 1e-9 * Math.abs(expected), `${actual} != ${expected}`);
}

// Where the eye ray through view point `u`, in image heights from the image
// centre, passes `elevationM`, as an offset from the point below the camera.
function rayOffsetM(camera: DroneCamera, u: number, elevationM: number): number {
  return u * 2 * Math.tan(camera.fieldOfViewDegrees * Math.PI / 360) * (camera.heightM - elevationM);
}

describe("playground drone camera", () => {
  test("showing more or less sea keeps the camera's height", () => {
    const wider = droneCameraShowing(camera, 2 * droneViewHeightM(camera));

    assert.equal(wider.heightM, camera.heightM);
    assertClose(droneViewHeightM(wider), 2 * droneViewHeightM(camera));
  });

  test("showing more sea than the widest lens can raises the camera", () => {
    const highest = droneCameraShowing(camera, 100_000);

    assertClose(highest.fieldOfViewDegrees, 170);
    assertClose(droneViewHeightM(highest), 100_000);
  });

  test("zooming or raising the camera keeps the terrain point under the cursor there", () => {
    // A 90° lens's image edge ray reaches as far sideways as it has descended.
    assertClose(0.5 * droneViewScaleM({ heightM: 1000, fieldOfViewDegrees: 90 }, 300), 700);
    const u = 0.37;
    const view = droneViewHeightM(camera);
    for (const elevationM of [0, 300]) {
      for (const next of [
        droneCameraShowing(camera, view / 2),
        droneCameraShowing(camera, view * 2),
        droneCameraShowing({ ...camera, heightM: 500 }, view),
        droneCameraShowing({ ...camera, heightM: 2000 }, view),
      ]) {
        const centerShiftM = u * droneAnchorShiftM(camera, next, elevationM);

        assertClose(
          rayOffsetM(camera, u, elevationM) - centerShiftM,
          rayOffsetM(next, u, elevationM),
        );
      }
    }
  });

  test("a point not below the camera anchors input at sea level", () => {
    assertClose(droneViewScaleM(camera, camera.heightM), droneViewHeightM(camera));
    const below = droneCameraShowing({ ...camera, heightM: 200 }, droneViewHeightM(camera));
    for (const [from, to] of [[camera, below], [below, camera]]) {
      assertClose(
        droneAnchorShiftM(from, to, 300),
        droneViewHeightM(from) - droneViewHeightM(to),
      );
    }
  });
});
