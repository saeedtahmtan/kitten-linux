# hw-detect.ps1 - hardware inventory with the same sections as hw-detect.sh.
function Sec($name) { ""; "[$name]" }
function KV($k, $v) { "$k=$v" }

"os=windows"

Sec system
$cs = Get-CimInstance Win32_ComputerSystem
KV machine ("{0} {1}" -f $cs.Manufacturer, $cs.Model)
KV memory_kib ([int]($cs.TotalPhysicalMemory / 1KB))

Sec cpu
Get-CimInstance Win32_Processor | ForEach-Object {
    KV cpu $_.Name
    KV cores $_.NumberOfCores
    KV threads $_.NumberOfLogicalProcessors
}

Sec gpu
Get-CimInstance Win32_VideoController | ForEach-Object {
    KV gpu ("{0} | {1}" -f $_.Name, $_.DriverVersion)
}

Sec storage
Get-CimInstance Win32_DiskDrive | ForEach-Object {
    KV disk ("{0} | {1} MB | {2}" -f $_.Model, [int]($_.Size / 1MB), $_.InterfaceType)
}

Sec pci
Get-CimInstance Win32_PnPEntity | Where-Object { $_.PNPDeviceID -like 'PCI\*' } |
    Sort-Object PNPDeviceID | ForEach-Object {
        KV pci ("{0} | {1} | {2}" -f $_.Class, $_.Name, $_.PNPDeviceID)
    }

Sec usb
Get-CimInstance Win32_PnPEntity | Where-Object { $_.PNPDeviceID -like 'USB\*' } |
    Sort-Object PNPDeviceID | ForEach-Object {
        KV usb ("{0} | {1} | {2}" -f $_.Class, $_.Name, $_.PNPDeviceID)
    }

Sec input
# Class is empty on some machines (e.g. ASUS TUF), so match ID/name instead.
Get-CimInstance Win32_PnPEntity |
    Where-Object { $_.PNPDeviceID -like 'HID\*' -or $_.Name -match 'Keyboard|Touchpad|Touch Pad|Mouse' } |
    Sort-Object PNPDeviceID | ForEach-Object {
        KV input ("{0} | {1}" -f $_.Name, $_.PNPDeviceID)
    }

Sec acpi
# ASUS WMI mapper (PNP0C14), ATK hotkey devices, and other ACPI nodes.
Get-CimInstance Win32_PnPEntity | Where-Object { $_.PNPDeviceID -like 'ACPI\*' } |
    Sort-Object PNPDeviceID | ForEach-Object {
        KV acpi ("{0} | {1}" -f $_.Name, $_.PNPDeviceID)
    }

Sec network
Get-CimInstance Win32_NetworkAdapter | Where-Object { $_.PhysicalAdapter } | ForEach-Object {
    KV net ("{0} | {1}" -f $_.Name, $_.MACAddress)
}
