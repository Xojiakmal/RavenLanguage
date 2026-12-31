#!/usr/bin/env python3
"""VS Code paketini (raven.vsix) yig'adi. Node paketlari kerak emas.

    python3 build.py && code --install-extension raven.vsix
"""
import json
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape, quoteattr

here = Path(__file__).resolve().parent
files = ["package.json", "extension.js", "language-configuration.json", "syntaxes/raven.tmLanguage.json", "README.md", "icon.png", "file.png", "file-dark.png"]
p = json.loads((here / "package.json").read_text())
kind = "Microsoft.VisualStudio"

manifest = f"""<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011" xmlns:d="http://schemas.microsoft.com/developer/vsx-schema-design/2011">
  <Metadata>
    <Identity Language="en-US" Id={quoteattr(p["name"])} Version={quoteattr(p["version"])} Publisher={quoteattr(p["publisher"])} />
    <DisplayName>{escape(p["displayName"])}</DisplayName>
    <Description xml:space="preserve">{escape(p["description"])}</Description>
    <Categories>{escape(",".join(p["categories"]))}</Categories>
    <Icon>extension/icon.png</Icon>
    <Properties>
      <Property Id="{kind}.Code.Engine" Value={quoteattr(p["engines"]["vscode"])} />
    </Properties>
  </Metadata>
  <Installation><InstallationTarget Id="{kind}.Code" /></Installation>
  <Dependencies />
  <Assets>
    <Asset Type="{kind}.Code.Manifest" Path="extension/package.json" Addressable="true" />
    <Asset Type="{kind}.Services.Content.Details" Path="extension/README.md" Addressable="true" />
    <Asset Type="{kind}.Services.Icons.Default" Path="extension/icon.png" Addressable="true" />
  </Assets>
</PackageManifest>
"""
types = """<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension=".json" ContentType="application/json" />
  <Default Extension=".js" ContentType="application/javascript" />
  <Default Extension=".md" ContentType="text/markdown" />
  <Default Extension=".png" ContentType="image/png" />
  <Default Extension=".vsixmanifest" ContentType="text/xml" />
</Types>
"""

out = here / "raven.vsix"
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("extension.vsixmanifest", manifest)
    z.writestr("[Content_Types].xml", types)
    for f in files:
        z.write(here / f, f"extension/{f}")
print(out)
