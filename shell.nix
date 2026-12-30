# Tools used at run time: ffmpeg/ffplay for live view.
{ pkgs ? import <nixpkgs> { } }:
pkgs.mkShell {
  packages = [ pkgs.ffmpeg ];
}
