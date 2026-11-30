part = "assembly"; // [assembly, back, stand, cap, fit]

/* [screen: waveshare 5-DSI-TOUCH-A] */
scr_w = 129.0;
scr_h = 72.8;
scr_r = 4.0;
scr_t = 5.6;
scr_plate = 2.2;
scr_standoff = 5.0;
corner_holes = [[6, 5.9], [123, 5.9], [6, 66.9], [123, 66.9]];
inner_screws = false;
inner_holes = [[51.5, 11.9], [109.5, 11.9], [51.5, 60.9], [109.5, 60.9]];

/* [shell] */
depth = 14;
wall = 2.0;
floor_t = 2.0;
round_r = 4.5;
fit = 0.2;
m25_clear = 2.8;
m25_head = 4.8;
m25_head_depth = 2.0;
boss_d = 7;

/* [ESP32-P4-Pico] */
pico_l = 57.3;
pico_w = 21.0;
pico_holes = [54.08, 17.78];
pico_usb_over = 1.66;
pico_standoff = 2.5;
pico_y = 25.9;
pico_pilot = 1.6;
pcb_t = 1.6;

/* [usb-c breakout (adafruit 4090)] */
bo_w = 12.7;
bo_l = 21.59;
bo_hole_in = 2.54;
bo_hole_along = [2.56, 2.56 + 16.51];
bo_usb_over = 1.36;
bo_pilot = 2.1;

/* [hidden usb-c pocket] */
pocket_x = 39.5;
pocket_len = 34;
pocket_wall = 1.6;
pocket_bevel = 1.2;
plug_w = 15;
plug_t = 8.6;
rec_z = 3.8;

/* [debug port + cover] */
port_w = 12.6;
port_h = 7.0;
port_gap = 0.3;
cap_fit = 0.1;

/* [stand] */
tilt = 60;
stand_w = 96;
stand_base = 3;
stand_back = 6;
stand_support = 42;
stand_lip = 3.5;
stand_lip_t = 3;
stand_clear = 0.4;
stand_arm = 16;
stand_open_from = 14;

/* [details] */
label = "slate";
label_font = "Atkinson Hyperlegible Next:style=Bold";

vents = true;

$fn = $preview ? 32 : 72;
eps = 0.01;

module rrect(w, h, r, inset = 0) {
    rr = max(r - inset, 0.5);
    translate([inset, inset])
        offset(r = rr) offset(delta = -rr) square([w - 2 * inset, h - 2 * inset]);
}

module slab(inset, z0, z1) {
    translate([0, 0, z0]) linear_extrude(z1 - z0) rrect(scr_w, scr_h, scr_r, inset);
}

function edge_profile(r, from) = concat(
    from > 0 ? [[2 * r - r * sin(from) - r * cos(from), 0, from]] : [],
    [for (a = [from : 5 : 90]) [r - r * sin(a), r - r * cos(a), a]]
);

module shell_outer() {
    hull() {
        for (p = edge_profile(round_r, 45)) slab(fit + p[0], p[1], p[1] + eps);
        slab(fit, round_r, depth);
    }
}

module shell_inner() {
    intersection() {
        hull() {
            for (p = edge_profile(round_r, 45))
                slab(fit + p[0] + wall * sin(p[2]), p[1] + wall * cos(p[2]), p[1] + wall * cos(p[2]) + eps);
            slab(fit + wall, round_r, depth + 1);
        }
        translate([-1, -1, floor_t]) cube([scr_w + 2, scr_h + 2, depth]);
    }
}

pico_x1 = scr_w - fit - wall - port_gap - pico_usb_over;
pico_x0 = pico_x1 - pico_l;
pico_z = floor_t + pico_standoff;
bo_x0 = pocket_x - bo_l / 2;
bo_y0 = pocket_len + bo_usb_over;
bo_z = rec_z + 1.63;

function pico_hole_pts() = [
    for (sx = [-1, 1], sy = [-1, 1])
        [(pico_x0 + pico_x1) / 2 + sx * pico_holes[0] / 2, pico_y + pico_w / 2 + sy * pico_holes[1] / 2]
];
function bo_hole_pts() = [for (x = bo_hole_along) [bo_x0 + x, bo_y0 + bo_hole_in]];

module screen_boss(p, corner) {
    top = depth - scr_standoff;
    c = [p[0] < scr_w / 2 ? 0 : scr_w, p[1] < scr_h / 2 ? 0 : scr_h];
    hull() {
        translate([p[0], p[1], 0]) cylinder(d = boss_d, h = top);
        if (corner)
            translate([c[0] + (p[0] - c[0]) * 0.35, c[1] + (p[1] - c[1]) * 0.35, 0])
                cylinder(d = 1, h = top);
    }
}

module screen_screw(p) {
    translate([p[0], p[1], -1]) cylinder(d = m25_clear, h = depth);
    translate([p[0], p[1], -1]) cylinder(d = m25_head, h = m25_head_depth + 1);
}

module stadium(w, h) {
    r = min(w, h) / 2 - 0.01;
    offset(r = r) offset(delta = -r) square([w, h], center = true);
}

module port(x_wall, y, z) {
    translate([x_wall, y, z])
        rotate([0, 90, 0])
            linear_extrude(wall * 3, center = true)
                stadium(port_h, port_w);
}

pocket_top = rec_z + plug_t / 2;

module pocket_housing() {
    translate([pocket_x - plug_w / 2 - pocket_wall, -1, 0])
        cube([plug_w + 2 * pocket_wall, pocket_len + pocket_wall + 1, pocket_top + pocket_wall]);
}

module pocket_cut() {
    translate([pocket_x - plug_w / 2, -5, -1]) cube([plug_w, pocket_len + 5, pocket_top + 1]);
    hull() {
        translate([pocket_x - plug_w / 2 - pocket_bevel, -5, -1])
            cube([plug_w + 2 * pocket_bevel, pocket_len + 5 + pocket_bevel, 1 + eps]);
        translate([pocket_x - plug_w / 2, -5, pocket_bevel]) cube([plug_w, pocket_len + 5, eps]);
    }
    translate([pocket_x - 4.9, pocket_len - 1, rec_z - 2]) cube([9.8, pocket_wall + 2, 4]);
}

module vent_slots() {
    for (i = [0 : 3])
        translate([pico_x0 + 8 + i * 7.5, pico_y + 3, -1])
            hull() {
                cylinder(d = 3, h = floor_t + 2);
                translate([0, pico_w - 6, 0]) cylinder(d = 3, h = floor_t + 2);
            }
}

module back_label() {
    translate([46, 52, -eps])
        linear_extrude(0.6 + eps)
            mirror([1, 0, 0])
                text(label, size = 10, font = label_font, halign = "center", valign = "center");
}

module back() {
    difference() {
        union() {
            difference() {
                shell_outer();
                shell_inner();
            }
            intersection() {
                shell_outer();
                union() {
                    for (p = corner_holes) screen_boss(p, true);
                    for (p = inner_holes) screen_boss(p, false);
                    for (p = pico_hole_pts())
                        translate([p[0], p[1], 0]) cylinder(d = 4.2, h = pico_z);
                    for (p = bo_hole_pts())
                        translate([p[0], p[1], 0]) cylinder(d = 5.6, h = bo_z);
                    pocket_housing();
                }
            }
        }
        for (p = concat(corner_holes, inner_screws ? inner_holes : [])) screen_screw(p);
        for (p = pico_hole_pts()) translate([p[0], p[1], floor_t * 0.3]) cylinder(d = pico_pilot, h = 20);
        for (p = bo_hole_pts()) translate([p[0], p[1], floor_t * 0.5]) cylinder(d = bo_pilot, h = 20);
        port(scr_w - fit - wall / 2, pico_y + pico_w / 2, pico_z + pcb_t + 1.63);
        pocket_cut();
        if (vents) vent_slots();
        if (label != "") back_label();
    }
}

dev_t = scr_t + depth;

function dev_pt(u, v, y0, z0) = [y0 + u * cos(tilt) + v * sin(tilt), z0 + u * sin(tilt) - v * cos(tilt)];

module device_slab(grow = 0) {
    y0 = stand_lip_t;
    z0 = stand_base + dev_t * cos(tilt);
    translate([-grow, 0, 0])
        multmatrix([
            [1, 0, 0, 0],
            [0, cos(tilt), sin(tilt), y0],
            [0, sin(tilt), -cos(tilt), z0],
            [0, 0, 0, 1]
        ])
            translate([0, -grow, -grow]) cube([stand_w + 2 * grow + 20, scr_h + 2 * grow, dev_t + 2 * grow]);
}

module stand() {
    y0 = stand_lip_t;
    z0 = stand_base + dev_t * cos(tilt);
    top_back = dev_pt(stand_support, dev_t, y0, z0);
    front = dev_pt(stand_lip, -stand_lip_t, y0, z0);
    by = top_back[0] + stand_back;
    difference() {
        intersection() {
            rotate([90, 0, 90])
                linear_extrude(stand_w)
                    offset(r = 1.2) offset(delta = -1.2) offset(r = -1.5) offset(delta = 1.5) polygon([
                        [0, 0], [by, 0], [by, top_back[1]], top_back,
                        dev_pt(stand_lip, dev_t / 2, y0, z0), dev_pt(stand_lip, 0, y0, z0),
                        front, [0, front[1]]
                    ]);
            hull() {
                for (x = [1.5, stand_w - 1.5]) translate([x, 1.5, 0]) cylinder(r = 1.5, h = 200);
                for (x = [3, stand_w - 3]) translate([x, by - 3, 0]) cylinder(r = 3, h = 200);
            }
        }
        translate([-10, 0, 0]) device_slab(stand_clear);
        multmatrix([
            [1, 0, 0, 0],
            [0, cos(tilt), sin(tilt), y0],
            [0, sin(tilt), -cos(tilt), z0],
            [0, 0, 0, 1]
        ])
            translate([stand_arm, stand_open_from, dev_t - 1]) linear_extrude(100) rrect(stand_w - 2 * stand_arm, 200, 6);
        multmatrix([
            [1, 0, 0, 0],
            [0, cos(tilt), sin(tilt), y0],
            [0, sin(tilt), -cos(tilt), z0],
            [0, 0, 0, 1]
        ]) {
            cx = pocket_x - (scr_w - stand_w) / 2;
            translate([cx - plug_w / 2 - 2, -60, dev_t - pocket_top - 1]) linear_extrude(100) rrect(plug_w + 4, 60 + stand_open_from + 7, 3);
        }
        for (x = [14, stand_w - 14], y = [11, by - 11])
            translate([x, y, -eps]) cylinder(d = 8.4, h = 1.2);
    }
}

module screen_dummy() {
    color([0.12, 0.12, 0.13]) translate([0, 0, depth]) linear_extrude(scr_t) rrect(scr_w, scr_h, scr_r);
    color([0.05, 0.05, 0.06]) translate([5.26, 5.26, depth + scr_t - 0.3]) cube([110.32, 62.28, 0.31]);
}

module pico_dummy() {
    color("darkslategray") translate([pico_x0, pico_y, pico_z]) cube([pico_l, pico_w, pcb_t]);
    color("silver") translate([pico_x1 - 7, pico_y + 6.03, pico_z + pcb_t]) cube([7 + pico_usb_over, 8.94, 3.26]);
}

module breakout_dummy() {
    color("purple") translate([bo_x0, bo_y0, bo_z]) cube([bo_l, bo_w, pcb_t]);
    color("silver") translate([pocket_x - 4.47, pocket_len, rec_z - 1.63]) cube([8.94, 7.35, 3.26]);
}

module plug_dummy() {
    color([0.2, 0.2, 0.22]) translate([pocket_x, pocket_len - 6.6, rec_z]) rotate([90, 0, 0])
        linear_extrude(18) stadium(12, 6.5);
    color("silver") translate([pocket_x, pocket_len, rec_z]) rotate([90, 0, 0])
        linear_extrude(6.6) stadium(8.25, 2.4);
}

module cap() {
    linear_extrude(1.2) stadium(port_w + 2.4, port_h + 2.4);
    translate([0, 0, 1.2 - eps]) linear_extrude(wall + port_gap - 0.3 + eps) stadium(port_w - 2 * cap_fit, port_h - 2 * cap_fit);
}

module assembly() {
    y0 = stand_lip_t;
    z0 = stand_base + dev_t * cos(tilt);
    color([0.85, 0.82, 0.88]) stand();
    translate([(stand_w - scr_w) / 2, 0, 0])
        multmatrix([
            [1, 0, 0, 0],
            [0, cos(tilt), sin(tilt), y0],
            [0, sin(tilt), -cos(tilt), z0],
            [0, 0, 0, 1]
        ])
            translate([0, 0, dev_t]) mirror([0, 0, 1]) {
                color([0.96, 0.62, 0.76]) back();
                screen_dummy();
                pico_dummy();
                breakout_dummy();
                plug_dummy();
            }
}

module fit_test() {
    difference() {
        union() {
            linear_extrude(1.2) difference() {
                rrect(scr_w, scr_h, scr_r, fit);
                rrect(scr_w, scr_h, scr_r, fit + 12);
            }
            for (p = inner_holes) translate([p[0], p[1], 0]) cylinder(d = 7, h = 1.2);
            translate([pico_x0, pico_y, 0]) cube([pico_l, pico_w, 1.2]);
            translate([bo_x0, bo_y0, 0]) cube([bo_l, bo_w, 1.2]);
            hull() for (p = [inner_holes[0], inner_holes[2]]) translate([p[0], p[1], 0]) cylinder(d = 3, h = 1.2);
            hull() for (p = [inner_holes[1], inner_holes[3]]) translate([p[0], p[1], 0]) cylinder(d = 3, h = 1.2);
        }
        for (p = concat(corner_holes, inner_holes)) translate([p[0], p[1], -1]) cylinder(d = m25_clear, h = 5);
        for (p = pico_hole_pts()) translate([p[0], p[1], -1]) cylinder(d = 2.2, h = 5);
        for (p = bo_hole_pts()) translate([p[0], p[1], -1]) cylinder(d = 2.7, h = 5);
    }
}

if (part == "back") back();
else if (part == "fit") fit_test();
else if (part == "stand") stand();
else if (part == "cap") cap();
else assembly();
