// A camera `heightM` above mean sea level looking straight down through a
// rectilinear lens of this vertical field of view.
export type DroneCamera = { heightM: number; fieldOfViewDegrees: number };

export const droneFieldOfViewLimitsDegrees = { min: 0.01, max: 170 };
export const droneViewHeightLimitsM = { min: 0.1, max: 1e7 };

export function droneViewHeightM(camera: DroneCamera): number {
  return 2 * camera.heightM * Math.tan(camera.fieldOfViewDegrees * Math.PI / 360);
}

export function droneFieldOfViewDegrees(viewHeightM: number, heightM: number): number {
  return 2 * Math.atan(viewHeightM / (2 * heightM)) * 180 / Math.PI;
}

// The camera with a lens that shows `viewHeightM` of sea. Where no lens is wide
// enough, the camera rises.
export function droneCameraShowing(camera: DroneCamera, viewHeightM: number): DroneCamera {
  const heightM = Math.max(
    camera.heightM,
    viewHeightM / (2 * Math.tan(droneFieldOfViewLimitsDegrees.max * Math.PI / 360)),
  );
  return { heightM, fieldOfViewDegrees: droneFieldOfViewDegrees(viewHeightM, heightM) };
}

// Metres per image height between the point below the camera and where the eye
// ray through a view point passes `elevationM`. A point not below the camera
// cannot be seen, so sea level stands in for it.
export function droneViewScaleM(camera: DroneCamera, elevationM: number): number {
  const anchorM = elevationM < camera.heightM ? elevationM : 0;
  return droneViewHeightM(camera) * (1 - anchorM / camera.heightM);
}

// How far the camera moves, in metres per image height of the cursor's offset
// from the image centre, to keep the point at `elevationM` under the cursor
// as `camera` becomes `next`. Sea level stands in for a point not below both.
export function droneAnchorShiftM(camera: DroneCamera, next: DroneCamera, elevationM: number): number {
  const anchorM = elevationM < Math.min(camera.heightM, next.heightM) ? elevationM : 0;
  return droneViewScaleM(camera, anchorM) - droneViewScaleM(next, anchorM);
}
