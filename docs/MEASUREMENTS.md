# What the numbers mean

System tools often show different numbers for the same thing. This page says what SlothBar measures, where it comes from, and why it can differ. A reading that is not available is shown as missing, with a reason, and never as zero.

## Processor

| Number | Meaning |
|---|---|
| Use | Share of time in which processors were not idle. 100% means that every logical processor was busy |
| Use of a process | The same scale. A process that keeps one of eight processors busy shows 12.5% |
| Processes together | Often less than the whole. A program that starts and ends between two samples counts in the total but is never listed, and so does work of the system that belongs to no process. Building software is a typical case |
| Frequency on Windows | Rated speed times the current performance, so it can be above the rated speed |
| Temperature | Linux: the package sensor. Windows: not available without a driver, which SlothBar does not ship |
| Power | Whole packages. Windows: the `Energy Meter` counters, where the computer has them. Linux: energy counters that only an administrator can read |

**Task Manager can differ:** it shows "utility", which also weighs the clock speed. It reads higher while a processor boosts and lower while it saves power.

## Memory

| Number | Meaning |
|---|---|
| Installed | What is built in. The total is slightly lower, because the hardware reserves some |
| Used | Total minus what programs could get without swapping. File caches are therefore not "used" |
| Cached on Windows | Standby and modified pages, as Task Manager adds them up |
| Compressed | What the compressed pages occupy, not their original size |
| Pressure on Windows | The system's own low-memory signal, so it knows only "normal" and "critical" |
| Pressure on Linux | From the share of time in which programs waited for memory |
| Memory of a process | Includes shared pages, so adding up processes gives too much |
| Private memory of a process | Can be added up. On Linux, forked processes that still share memory each count their part, measured every 10 seconds. The kernel gives this only for your own programs. Memory that other users' programs share after a fork counts in each of them |

## Graphics

- **Use is that of the busiest engine**, as in Task Manager. Engines for 3D, video and copying work at the same time, so adding them up would mean nothing.
- **Use of an application** is read in the same way, per engine and device.
- **Memory of a process** comes from a Windows counter that [can be too high on some Windows 10 versions](https://learn.microsoft.com/troubleshoot/windows-client/performance/gpu-process-memory-counters-report-wrong-value).
- **Temperature, clock, power and fan** come from Windows or the graphics driver. Power on Windows is available for NVIDIA only.
- **A laptop's second graphics processor may sleep.** After ten seconds without work, SlothBar stops asking for its temperature, clock, power and fan, because the question can keep it awake.

## Disks

- **Activity** is the share of time in which the disk had at least one request.
- **Read and write rates of a process** count every kind of file on Windows, including network files. On Linux they count what came from or went to a disk.
- **Totals of a program** are saved only after you choose **Start tracking** under **Disks**. They add up what every process with that name read and wrote while SlothBar was running and not paused. Programs of the same name share one row. Nothing is added for a gap of more than 60 seconds between two looks, such as a pause, because nobody knows when the bytes in it moved. A shorter pause is counted. On Windows, what a program does between SlothBar's last look and its end is missing, and so is a program that starts and ends between two looks. On Linux, these bytes are counted for the program that started it.
- **Totals on Windows are not wear of the disk.** Windows counts a write when the program makes it, even if it goes to a network drive or is overwritten before it reaches the disk. Exact figures need administrator rights, so SlothBar does not use them.
- **Child programs on Linux.** Linux adds what an ended child program did to its parent. SlothBar takes that off again for every child that it saw, so that a terminal is not blamed for what was started in it.
- **Disk health** is checked every five minutes in Balanced mode. A failure prediction or a serious controller warning can mean Bad. Low endurance (10% or less), media errors, damaged or pending hard disk sectors and a temperature warning can mean Caution. A drive needs an actual failure prediction result or a controller health report for Good. A life percentage alone cannot establish that.
- **TBW** is cumulative host data written, distinct from the maker’s endurance rating and physical flash writes. The [NVMe health log](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_health_info_log) counts thousands of 512-byte units. SlothBar multiplies by 512,000 once. UDisks2 already returns bytes for NVMe. ATA device statistics use the identified logical sector size. Without a known conversion the number stays in the attribute list and the byte total stays unavailable.
- **Life left** is remaining rated endurance. NVMe usage can exceed 100%, in which case the remaining percentage is zero. It is not a prediction of a failure date.
- **Temperature** uses a reported warning or critical limit when present. The fallback alert policy for rotational disks is 60 °C. It does not claim that the maker reported that limit. There is no fallback limit for solid-state disks.
- **Windows** checks power before asking for device reports. A sleeping or unconfirmed drive keeps the previous reading in memory when available. Some drivers offer only temperature or inventory. No permission prompt is needed for SlothBar to run.
- **Linux** uses sysfs and reports already cached by [UDisks2 for ATA](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.Drive.Ata.html) and [NVMe](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.NVMe.Controller.html). It never requests a SMART refresh or activates the service. A report older than one hour is excluded from new history and alerts. The service may omit raw attributes, units and lifetime transfers.
- **macOS** shows activity where available. Disk health is not available yet.

## Sensors and batteries

- **Thermal zones on Windows** are places that the computer's maker chose. A zone is not the processor's own temperature, and some computers report a fixed number.
- **Battery power** is negative while discharging.
- **Battery health** is the full capacity now against the capacity by design, at most 100%.
