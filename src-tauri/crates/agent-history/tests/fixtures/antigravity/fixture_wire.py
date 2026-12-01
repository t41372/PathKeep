"""Print the tagged synthetic protobuf fields as SQL blobs. Standard library only."""

MAIN = "10000000-0000-4000-8000-000000000001"
CHILD = "10000000-0000-4000-8000-000000000002"
LEGACY = "10000000-0000-4000-8000-000000000003"
CREATED = 1767225600
UPDATED = 1767312000


def varint(number):
    result = bytearray()
    while number >= 128:
        result.append(128 | (number & 127))
        number >>= 7
    result.append(number)
    return bytes(result)


def integer(tag, value):
    return varint(tag << 3) + varint(value)


def field(tag, value):
    if isinstance(value, str):
        value = value.encode("utf-8")
    return varint((tag << 3) | 2) + varint(len(value)) + value


def show(label, value):
    print(f"{label}  x'{value.hex()}'")


def workspace(uri):
    return field(1, field(1, uri))


def metadata(ordinal, producer, call=b""):
    timestamp = integer(1, CREATED + ordinal) + integer(2, 123456789)
    return field(1, timestamp) + integer(3, producer) + call


def step(label, ordinal, kind, meta, payload):
    show(f"{label} steps[{ordinal}].metadata", meta)
    show(f"{label} steps[{ordinal}].step_payload",
         integer(1, kind) + integer(4, 3) + field(5, meta) + payload)


def summary(title, count):
    return (field(1, title) + integer(2, count) + field(3, integer(1, UPDATED))
            + field(7, integer(1, CREATED)))


if __name__ == "__main__":
    folders = workspace("file:///synthetic/orchard") + workspace("file:///synthetic/maps")
    trajectory = folders + field(2, integer(1, CREATED))
    show("coordinator trajectory_metadata_blob.data", trajectory)
    show("worker trajectory_metadata_blob.data", trajectory + field(5, MAIN))

    call = field(1, "call-map") + field(2, "view_file") + field(3, '{"path":"map.txt"}')
    prompt = "Map the orchard."
    media = field(1, "image/png") + field(5, f"brain/{MAIN}/map.png")
    user = field(2, prompt) + field(3, field(1, prompt)) + field(9, media)
    reply = (field(1, "Here is the map.") + field(3, "Check the legend.")
             + field(6, "map-reply") + field(7, call))
    step("coordinator", 0, 14, metadata(0, 4), field(19, user))
    step("coordinator", 1, 15, metadata(1, 2), field(20, reply))
    step("coordinator", 2, 132, metadata(2, 2, field(4, call)),
         field(140, field(2, field(1, "Synthetic map legend"))))
    step("coordinator", 3, 127, metadata(3, 2), field(143, field(10, field(1, CHILD))))
    step("coordinator", 4, 23, metadata(4, 2), field(30, field(5, "Map drafted.")))
    show("coordinator parent_references.data", integer(2, 2) + integer(5, 2) + field(6, MAIN))
    step("worker", 0, 14, metadata(0, 4), field(19, field(3, field(1, "Synthetic worker assignment."))))

    show("catalogue coordinator raw_summary", summary("Orchard survey", 5))
    show("catalogue legacy raw_summary", summary("Previous survey", 12))
    entry = field(1, LEGACY) + field(2, summary("Earlier orchard survey", 12))
    modification = field(1, LEGACY) + integer(2, UPDATED)
    print("summary-map.hex ", (field(1, entry) + field(2, modification)).hex())
