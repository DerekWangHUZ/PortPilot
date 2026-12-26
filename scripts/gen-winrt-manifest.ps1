param(
    [Parameter(Mandatory=$true)][string]$InAppxManifest,
    [Parameter(Mandatory=$true)][string]$OutAppManifest
)

$ErrorActionPreference = "Stop"

$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine("<?xml version='1.0' encoding='utf-8' standalone='yes'?>")
[void]$sb.AppendLine("<assembly manifestVersion='1.0'")
[void]$sb.AppendLine("    xmlns:asmv3='urn:schemas-microsoft-com:asm.v3'")
[void]$sb.AppendLine("    xmlns:winrtv1='urn:schemas-microsoft-com:winrt.v1'")
[void]$sb.AppendLine("    xmlns='urn:schemas-microsoft-com:asm.v1'>")

if ($InAppxManifest -and (Test-Path $InAppxManifest)) {
    [xml]$doc = Get-Content -Path $InAppxManifest -Raw -Encoding UTF8
    $nsmgr = New-Object System.Xml.XmlNamespaceManager($doc.NameTable)
    $nsmgr.AddNamespace("m", "http://schemas.microsoft.com/appx/manifest/foundation/windows10")

    foreach ($factory in $doc.SelectNodes("./m:Package/m:Extensions/m:Extension/m:InProcessServer", $nsmgr)) {
        $dllFile = $factory.SelectSingleNode("./m:Path", $nsmgr).InnerText
        [void]$sb.AppendLine("    <asmv3:file name='$dllFile'>")
        foreach ($typeNode in $factory.SelectNodes("./m:ActivatableClass", $nsmgr)) {
            $typeName = $typeNode.GetAttribute("ActivatableClassId")
            [void]$sb.AppendLine("        <winrtv1:activatableClass name='$typeName' threadingModel='both'/>")
        }
        [void]$sb.AppendLine("    </asmv3:file>")
    }

    foreach ($stub in $doc.SelectNodes("./m:Package/m:Extensions/m:Extension/m:ProxyStub", $nsmgr)) {
        $dllFile = $stub.SelectSingleNode("./m:Path", $nsmgr).InnerText
        if ($dllFile -eq "PushNotificationsLongRunningTask.ProxyStub.dll" -or $dllFile -eq "Microsoft.Windows.Widgets.dll") {
            continue
        }
        $classId = $stub.GetAttribute("ClassId")
        $classAdded = $false
        [void]$sb.AppendLine("    <asmv3:file name='$dllFile'>")
        foreach ($iface in $stub.SelectNodes("./m:Interface", $nsmgr)) {
            if (-not $classAdded) {
                [void]$sb.AppendLine("        <asmv3:comClass clsid='{$classId}'/>")
                $classAdded = $true
            }
            $iid = $iface.GetAttribute("InterfaceId")
            $name = $iface.GetAttribute("Name")
            [void]$sb.AppendLine("        <asmv3:comInterfaceProxyStub name='$name' iid='{$iid}'/>")
        }
        [void]$sb.AppendLine("    </asmv3:file>")
    }
}

[void]$sb.AppendLine("</assembly>")

$parent = Split-Path -Parent $OutAppManifest
if ($parent -and -not (Test-Path $parent)) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
[System.IO.File]::WriteAllText($OutAppManifest, $sb.ToString(), [System.Text.UTF8Encoding]::new($false))
