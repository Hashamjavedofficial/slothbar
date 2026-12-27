"""UI icons on a 16-unit grid, 1.5-unit round stroke. Edit the paths here, then run build.py."""
ICONS = {
    "cpu": "M4.5 4.5H11.5V11.5H4.5ZM6.5 1.8V4.5M9.5 1.8V4.5M6.5 11.5V14.2M9.5 11.5V14.2M1.8 6.5H4.5M1.8 9.5H4.5M11.5 6.5H14.2M11.5 9.5H14.2",
    "gpu": "M1.8 3V13.5M1.8 4.5H14.2V11H1.8M10.5 7.75A2 2 0 1 1 6.5 7.75A2 2 0 1 1 10.5 7.75M5 11V13H9V11",
    "ram": "M1.8 5H14.2V11H1.8ZM4.5 7.2V8.8M8 7.2V8.8M11.5 7.2V8.8M4 11V13M8 11V13M12 11V13",
    "disk": "M2.5 9L4.2 3.5H11.8L13.5 9V12.5H2.5ZM2.5 9H13.5M11 10.8H11.1",
    "down": "M8 2.5V13M3.8 8.8L8 13L12.2 8.8",
    "up": "M8 13.5V3M3.8 7.2L8 3L12.2 7.2",
    "temperature": "M6 9.2V3.8A2 2 0 0 1 10 3.8V9.2A3 3 0 1 1 6 9.2ZM8 6.5V11",
    "battery": "M1.8 5H12.5V11H1.8ZM14.2 7V9M4.2 7.2V8.8M6.8 7.2V8.8",
    "ethernet": "M3 3H13V10H11V12.5H5V10H3ZM6 3V5.2M8 3V5.2M10 3V5.2",
    "wifi": "M1.8 6.2A9 9 0 0 1 14.2 6.2M4.2 8.8A5.5 5.5 0 0 1 11.8 8.8M8 12H8.1",
    "vpn": "M8 1.8L13 3.8V7.8C13 11 10.8 13.2 8 14.2C5.2 13.2 3 11 3 7.8V3.8ZM6 8L7.5 9.5L10.2 6.5",
    "pin": "M5.5 2H10.5L10 7L12 9.5H4L6 7ZM8 9.5V14",
    "close": "M3.8 3.8L12.2 12.2M12.2 3.8L3.8 12.2",
    "search": "M11 7A4 4 0 1 1 3 7A4 4 0 1 1 11 7M10 10L13.5 13.5",
    "settings": "M2 4.5H8M11.5 4.5H14M2 11.5H4.5M8 11.5H14M11.5 4.5A1.75 1.75 0 1 1 8 4.5A1.75 1.75 0 1 1 11.5 4.5M8 11.5A1.75 1.75 0 1 1 4.5 11.5A1.75 1.75 0 1 1 8 11.5",
    "sort-descending": "M4.5 3V13M2.2 10.7L4.5 13L6.8 10.7M9 4H14M9 8H12.5M9 12H11",
    "chevron-right": "M6 3.5L10.5 8L6 12.5",
    "chevron-down": "M3.5 6L8 10.5L12.5 6",
    "open-dashboard": "M9.5 2.5H13.5V6.5M13.5 2.5L8 8M11.5 9V13.5H2.5V4.5H7",
    "history": "M2.5 8A5.5 5.5 0 1 0 4.2 4M2.5 2.5V5.2H5.2M8 5V8.2L10.2 9.8",
    "warning": "M8 2.2L14.2 13H1.8ZM8 6.2V9.2M8 11.1H8.1",
    "info": "M14 8A6 6 0 1 1 2 8A6 6 0 1 1 14 8M8 7.5V11M8 5.1H8.1",
    "locked": "M3.5 7H12.5V13.5H3.5ZM5.5 7V4.8A2.5 2.5 0 0 1 10.5 4.8V7",
    "unsupported": "M14 8A6 6 0 1 1 2 8A6 6 0 1 1 14 8M3.8 3.8L12.2 12.2",
    "check": "M3 8.5L6.5 12L13 4.5",
    "pause": "M5.5 3.5V12.5M10.5 3.5V12.5",
    "drag": "M5.5 4H5.6M10.5 4H10.6M5.5 8H5.6M10.5 8H10.6M5.5 12H5.6M10.5 12H10.6",
    "hide-details": "M2 8C4 5 6 4 8 4C10 4 12 5 14 8C12 11 10 12 8 12C6 12 4 11 2 8ZM3 13L13 3",
    "compact": "M2 3H14V13H2V3M8.5 13V8.5H14",
    "export": "M8 10V2.5M5 5.2L8 2.5L11 5.2M3 9.5V13.5H13V9.5",
    "speed-test": "M2 11.5A6 6 0 1 1 14 11.5M8 11.5L11 6.5",
    "more": "M3.5 8H3.6M8 8H8.1M12.5 8H12.6",
}


def icon_svg(name, color="currentColor"):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="{ICONS[name]}" fill="none" '
            f'stroke="{color}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>\n')
