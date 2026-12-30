import React from 'react';
import { PluginPage } from '../components/plugins/PluginPage';
import { ViewShell } from './ViewShell';

export const PluginsView: React.FC = () => <ViewShell viewClass="plugins-view"><PluginPage /></ViewShell>;
