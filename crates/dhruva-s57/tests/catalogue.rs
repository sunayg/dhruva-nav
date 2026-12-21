// SPDX-License-Identifier: GPL-3.0-or-later

//! Readable names and values from the S-57 catalogue.

use dhruva_s57::catalogue::{attribute_name, describe_value, object_class_name};

#[test]
fn describes_classes_and_values() {
    assert_eq!(object_class_name("DEPARE"), Some("Depth area"));
    // Quoted names with a comma in them.
    assert_eq!(object_class_name("BOYLAT"), Some("Buoy, lateral"));
    assert_eq!(object_class_name("NOSUCH"), None);
    assert_eq!(attribute_name("COLOUR"), Some("Colour"));
    assert_eq!(attribute_name("DRVAL1"), Some("Depth range value 1"));
    assert_eq!(attribute_name("NOSUCH"), None);

    // Enumerated (E) and list (L) values.
    assert_eq!(describe_value("COLOUR", "3"), "red");
    assert_eq!(describe_value("COLOUR", "1,3"), "white, red");
    assert_eq!(describe_value("CATLAM", "1"), "port-hand lateral mark");
    // An item not in the table stays as it is.
    assert_eq!(describe_value("COLOUR", "1,99"), "white, 99");

    // Units.
    assert_eq!(describe_value("VALSOU", "2.4"), "2.4 m");
    assert_eq!(describe_value("DRVAL1", "5"), "5 m");
    assert_eq!(describe_value("VALNMR", "12"), "12 nm");
    assert_eq!(describe_value("SIGPER", "4"), "4 s");
    assert_eq!(describe_value("ORIENT", "45"), "45°");
    assert_eq!(describe_value("SECTR2", "180.5"), "180.5°");

    // Anything else: the raw value.
    assert_eq!(describe_value("OBJNAM", "Ambrose"), "Ambrose");
    assert_eq!(describe_value("NOSUCH", "7"), "7");
    assert_eq!(describe_value("SCAMIN", "22000"), "22000");
    assert_eq!(describe_value("VALSOU", ""), "");
}
