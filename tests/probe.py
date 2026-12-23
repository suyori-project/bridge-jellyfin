"""Run the released Jellyfin client against the bridge, following no external URLs."""

import logging
import sys
from pathlib import Path
from urllib.parse import urljoin, urlsplit
from uuid import UUID

import requests
from jellyfin_apiclient_python import JellyfinClient

logging.disable(logging.CRITICAL)


def probe(origin, core_ca=None):
    client = JellyfinClient()
    client.config.app("Bridge test", "1.0", "test", "local-device")
    client.config.data["auth.ssl"] = False
    client.auth.connect_to_address(origin)
    credential = Path("/run/test-session").read_text()
    auth = client.auth.login(origin, "default", credential)
    assert auth and auth["AccessToken"] != credential
    assert UUID(auth["User"]["Id"]).int and UUID(auth["ServerId"]).int

    http = requests.Session()
    http.trust_env = False

    def fetch(url, status, *, authenticated=False, method="GET"):
        target = urljoin(origin, url)
        assert urlsplit(target).netloc == urlsplit(origin).netloc
        assert urlsplit(target).scheme == "http" and credential not in target
        headers = {"X-Emby-Token": auth["AccessToken"]} if authenticated else {}
        result = http.request(
            method, target, headers=headers, timeout=10, allow_redirects=False
        )
        assert result.status_code == status
        assert "no-store" in result.headers["Cache-Control"]
        return result

    fetch("/Items", 401)
    api = client.jellyfin
    views = {view["Name"]: view["Id"] for view in api.get_views()["Items"]}
    assert set(views) == {"Anime", "Movies", "Shows"}
    page = api.get_user_items(parent_id=views["Movies"], start_index=200, limit=1)
    assert page["TotalRecordCount"] == 201 and page["Items"][0]["Name"] == "Movie 201"
    series = api.get_user_items(parent_id=views["Shows"])["Items"][0]
    assert series["Type"] == "Series"
    seasons = api.get_seasons(series["Id"])["Items"]
    assert [s["IndexNumber"] for s in seasons] == [1, 2]
    episode = api.get_episodes(series["Id"], season_id=seasons[1]["Id"])["Items"][0]
    item_id = episode["Id"]
    assert UUID(item_id).int and episode["SeriesId"] == series["Id"]
    detail = api.get_item(item_id)
    assert detail["Type"] == "Episode" and detail["Name"] == "Return"
    image = api.image_url(item_id, index=0, tag=detail["ImageTags"]["Primary"])
    assert fetch(image, 307).headers["Location"].endswith("/cover.jpg")
    inventory = api.get_play_info(item_id, is_playback=False)
    option = inventory["MediaSources"][0]["Id"]
    assert UUID(option).int and option == detail["MediaSources"][0]["Id"]
    info = api.get_play_info(item_id, media_source_id=option)
    assert len(info["MediaSources"]) == 1
    source = info["MediaSources"][0]
    assert source["SupportsDirectPlay"] and not source["SupportsTranscoding"]
    assert not source["RequiredHttpHeaders"] and "video.example.test" not in str(info)
    assert credential not in str(info) and credential not in str(auth)
    event = {
        "ItemId": item_id,
        "MediaSourceId": source["Id"],
        "PlaySessionId": info["PlaySessionId"],
        "PositionTicks": 0,
    }
    api.session_playing(event)
    print("restart", flush=True)
    assert input() == "continue"
    relay_location = None
    for url, authenticated in [
        (api.video_url(item_id, media_source_id=source["Id"]), False),
        (source["DirectStreamUrl"], True),
        (source["Path"], True),
    ]:
        stream = fetch(url, 307, authenticated=authenticated)
        location = stream.headers["Location"]
        parsed = urlsplit(location)
        assert parsed.path.startswith("/media/streams/")
        assert "video.example.test" not in location
        assert not stream.content
        relay_location = location
    # Verify real byte-range seeking against the authorized /media/ relay.
    verify_ca = core_ca if core_ca else False
    ranged = http.get(
        relay_location,
        headers={"Range": "bytes=0-15"},
        timeout=10,
        verify=verify_ca,
    )
    assert ranged.status_code == 206
    assert ranged.headers["Content-Range"].startswith("bytes 0-15/")
    assert ranged.content == b"0123456789abcdef"
    track = source["MediaStreams"][2]
    sidecar = api.subtitle_url(item_id, source["Id"], track["Index"], track["Codec"])
    assert b"Hello" in fetch(sidecar, 200).content
    event.update(PositionTicks=125_000_000, IsPaused=True)
    api.session_progress(event)
    event.update(PositionTicks=200_000_000, IsPaused=False)
    api.session_stop(event)
    # Ticket must be revoked immediately after stop.
    revoked = http.get(relay_location, timeout=10, verify=verify_ca)
    assert revoked.status_code == 410
    fetch("/Sessions/Logout", 204, authenticated=True, method="POST")
    fetch("/Users/Me", 401, authenticated=True)


if __name__ == "__main__":
    try:
        probe(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
    except Exception as error:  # noqa: BLE001 -- suppress credential-bearing client exceptions
        # Neither client exceptions nor request URLs are safe to log.
        tb = error.__traceback__
        while tb.tb_next and tb.tb_next.tb_frame.f_code.co_filename == __file__:
            tb = tb.tb_next
        sys.exit(f"Client check at line {tb.tb_lineno} failed ({type(error).__name__})")
