use std::collections::HashSet;

use disintegrate::{query, Event, StateQuery};

#[derive(Event, Clone, Debug, PartialEq)]
#[stream(ReadingEvent, [TemperatureRead])]
#[stream(SensorEvent, [SensorAdded, SensorRemoved], derive(Eq, Hash))]
#[stream(AllEvents, [SensorAdded, SensorRemoved, TemperatureRead])]
enum DomainEvent {
    SensorAdded {
        #[id]
        sensor_id: String,
    },
    SensorRemoved {
        #[id]
        sensor_id: String,
    },
    TemperatureRead {
        #[id]
        sensor_id: String,
        celsius: f64,
    },
}

#[test]
fn it_derives_a_stream_with_a_float_field() {
    let reading = ReadingEvent::TemperatureRead {
        sensor_id: "s1".to_string(),
        celsius: 21.5,
    };
    assert_eq!(reading.clone(), reading);
}

#[test]
fn it_derives_the_extra_traits_of_a_stream() {
    let mut events = HashSet::new();
    events.insert(SensorEvent::SensorAdded {
        sensor_id: "s1".to_string(),
    });
    events.insert(SensorEvent::SensorAdded {
        sensor_id: "s1".to_string(),
    });
    assert_eq!(events.len(), 1);
}

#[test]
fn it_derives_a_stream_selecting_every_variant() {
    let event = DomainEvent::SensorRemoved {
        sensor_id: "s1".to_string(),
    };
    let all: AllEvents = event.clone().try_into().unwrap();
    assert_eq!(DomainEvent::from(all), event);
}

#[derive(StateQuery, Clone, Debug)]
#[state_query(SensorEvent)]
struct Sensor<T: Clone + Send + Sync> {
    #[id]
    sensor_id: String,
    #[allow(dead_code)]
    metadata: T,
}

#[test]
fn it_derives_a_generic_state_query() {
    let sensor = Sensor {
        sensor_id: "s1".to_string(),
        metadata: 42u8,
    };
    assert_eq!(
        sensor.query::<i64>(),
        query!(SensorEvent; sensor_id == "s1")
    );
    let stream_query: disintegrate::StreamQuery<i64, DomainEvent> = sensor.into();
    assert_eq!(stream_query, query!(SensorEvent; sensor_id == "s1").cast());
}
