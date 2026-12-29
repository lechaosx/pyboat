use super::*;

/// What a reset leaves behind when the driver doesn't report it.
#[test]
fn commands_the_card_never_ran_fail_the_capture() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let mut encoder = device.create_command_encoder(&Default::default());
    let end = stamp_end(&device, &mut encoder);
    drop(encoder);
    queue.submit([]);
    assert!(check_end(&device, &end).is_err());
}

#[test]
fn a_lost_device_fails_the_capture() {
    let (_, device, queue) = pollster::block_on(hardware_device(wgpu::Features::empty())).unwrap();
    let mut encoder = device.create_command_encoder(&Default::default());
    let end = stamp_end(&device, &mut encoder);
    queue.submit([encoder.finish()]);
    device.destroy();
    assert!(check_end(&device, &end).is_err());
}
